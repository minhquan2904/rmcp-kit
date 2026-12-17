//! Protocol tests: tool list/annotations, user-credential forwarding qua HTTP router thật, error mapping.
mod support;

use std::sync::Arc;

use axum::http::Request;
use jira_mcp::domain::error::JiraError;
use jira_mcp::mcp::JiraMcp;
use rmcp_kit::config::{Auth, KitConfig};
use rmcp_kit::testing::{assert_tools, call_tool, client};
use support::fake_jira_api::FakeJiraApi;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const CRED: &str = "jira-pat-0123456789abcdef";

const READ_TOOLS: [&str; 4] = [
    "jira_get_issue",
    "jira_get_transitions",
    "jira_get_user_profile",
    "jira_search",
];

const ALL_TOOLS: [&str; 9] = [
    "jira_add_comment",
    "jira_add_worklog",
    "jira_create_issue",
    "jira_get_issue",
    "jira_get_transitions",
    "jira_get_user_profile",
    "jira_search",
    "jira_transition_issue",
    "jira_update_issue",
];

/// POST /mcp tools/call qua run::router thật ở chế độ user-credential.
async fn http_tools_call(
    fake: Arc<FakeJiraApi>,
    name: &str,
    args: serde_json::Value,
    credential: Option<&str>,
) -> (u16, String) {
    let cfg = KitConfig {
        bind: "127.0.0.1:0".parse().expect("bind"),
        allowed_hosts: vec!["localhost".into()],
        auth: Auth::UserCredential,
        max_inflight: 4,
    };
    let ct = CancellationToken::new();
    let app = rmcp_kit::run::router(&cfg, move || JiraMcp::new(Arc::clone(&fake), false), &ct);
    let mut builder = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("host", "localhost");
    if let Some(cred) = credential {
        builder = builder.header("x-mcp-user-credential", cred);
    }
    let req = builder
        .body(axum::body::Body::from(
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            })
            .to_string(),
        ))
        .expect("request");
    let response = app.oneshot(req).await.expect("router response");
    let (parts, body) = response.into_parts();
    let status = parts.status.as_u16();
    let bytes = axum::body::to_bytes(body, 1 << 20)
        .await
        .expect("body bytes");
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// `structuredContent.code` của một JSON-RPC tools/call result.
fn error_code(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body).expect("json body");
    v["result"]["structuredContent"]["code"]
        .as_str()
        .expect("structuredContent.code")
        .to_owned()
}

#[tokio::test]
async fn tools_list_all_names_annotations_and_descriptions() {
    let c = client(JiraMcp::new(Arc::new(FakeJiraApi::new()), false))
        .await
        .expect("client must initialize");
    let tools = c.list_tools(None).await.expect("tools/list must succeed");
    assert_tools(&tools, &ALL_TOOLS);

    for t in &tools.tools {
        let a = t.annotations.as_ref().expect("annotations");
        let read = READ_TOOLS.contains(&t.name.as_ref());
        assert_eq!(
            a.read_only_hint.unwrap_or(false),
            read,
            "{} read_only",
            t.name
        );
        assert_eq!(a.open_world_hint, Some(true), "{} open_world", t.name);
    }
    let add = tools
        .tools
        .iter()
        .find(|t| t.name == "jira_add_comment")
        .expect("jira_add_comment");
    assert_eq!(
        add.annotations
            .as_ref()
            .expect("annotations")
            .destructive_hint,
        Some(false),
        "add_comment is additive, not destructive"
    );
    let update = tools
        .tools
        .iter()
        .find(|t| t.name == "jira_update_issue")
        .expect("jira_update_issue");
    assert_eq!(
        update
            .annotations
            .as_ref()
            .expect("annotations")
            .idempotent_hint,
        Some(true),
        "update_issue is idempotent"
    );
    let _ = c.cancel().await;
}

#[tokio::test]
async fn read_only_lists_four_tools_and_rejects_write_calls() {
    let fake = Arc::new(FakeJiraApi::new());
    let c = client(JiraMcp::new(Arc::clone(&fake), true))
        .await
        .expect("client must initialize");
    let tools = c.list_tools(None).await.expect("tools/list must succeed");
    assert_tools(&tools, &READ_TOOLS);

    let r = call_tool(
        &c,
        "jira_add_comment",
        serde_json::json!({"issue_key": "PROJ-123", "comment": "hi"}),
    )
    .await;
    assert!(
        r.is_err(),
        "write tool must not be callable in read-only mode"
    );
    assert_eq!(fake.call_count(), 0, "no port call for a hidden write tool");
    let _ = c.cancel().await;
}

#[tokio::test]
async fn http_user_credential_reaches_port_exactly() {
    let fake = Arc::new(FakeJiraApi::new());
    let (status, body) = http_tools_call(
        Arc::clone(&fake),
        "jira_get_issue",
        serde_json::json!({"issue_key": "PROJ-123"}),
        Some(CRED),
    )
    .await;
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("\"ok\":true"), "body: {body}");
    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "port must be called once: {calls:?}");
    assert_eq!(calls[0].method, "get_issue");
    assert_eq!(calls[0].credential, CRED, "credential must be forwarded");
    assert_eq!(calls[0].issue_key.as_deref(), Some("PROJ-123"));
}

#[tokio::test]
async fn http_without_user_credential_is_401_and_no_port_call() {
    let fake = Arc::new(FakeJiraApi::new());
    let (status, body) = http_tools_call(
        Arc::clone(&fake),
        "jira_get_issue",
        serde_json::json!({"issue_key": "PROJ-123"}),
        None,
    )
    .await;
    assert_eq!(status, 401, "missing header must be 401, body: {body}");
    assert_eq!(fake.call_count(), 0, "no port call without credential");
}

#[tokio::test]
async fn in_process_without_credential_is_tool_unauthorized() {
    let fake = Arc::new(FakeJiraApi::new());
    let c = client(JiraMcp::new(Arc::clone(&fake), false))
        .await
        .expect("client must initialize");
    let r = call_tool(
        &c,
        "jira_search",
        serde_json::json!({"jql": "project = PROJ"}),
    )
    .await
    .expect("call must return");
    let sc = r.structured_content.expect("structuredContent");
    assert_eq!(sc["code"], "unauthorized", "got {sc}");
    assert_eq!(fake.call_count(), 0, "no port call without credential");
    let _ = c.cancel().await;
}

#[tokio::test]
async fn invalid_issue_key_is_invalid_input_without_port_call() {
    let fake = Arc::new(FakeJiraApi::new());
    let c = client(JiraMcp::new(Arc::clone(&fake), false))
        .await
        .expect("client must initialize");
    let r = call_tool(
        &c,
        "jira_get_issue",
        serde_json::json!({"issue_key": "../../x"}),
    )
    .await
    .expect("call must return");
    let sc = r.structured_content.expect("structuredContent");
    assert_eq!(sc["code"], "invalid_input", "got {sc}");
    assert_eq!(
        fake.call_count(),
        0,
        "invalid input must not reach the port"
    );
    let _ = c.cancel().await;
}

#[tokio::test]
async fn transition_fields_object_reaches_port_as_same_map() {
    let fake = Arc::new(FakeJiraApi::new());
    let fields = serde_json::json!({"resolution": {"name": "Done"}});
    let (status, body) = http_tools_call(
        Arc::clone(&fake),
        "jira_transition_issue",
        serde_json::json!({
            "issue_key": "PROJ-123",
            "transition_id": "31",
            "fields": fields
        }),
        Some(CRED),
    )
    .await;
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("\"ok\":true"), "body: {body}");
    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "port must be called once: {calls:?}");
    assert_eq!(calls[0].method, "transition_issue");
    assert_eq!(calls[0].fields, Some(fields));
}

#[tokio::test]
async fn transition_fields_json_string_reaches_port_as_same_map() {
    let fake = Arc::new(FakeJiraApi::new());
    let fields = serde_json::json!({"resolution": {"name": "Done"}});
    let (status, body) = http_tools_call(
        Arc::clone(&fake),
        "jira_transition_issue",
        serde_json::json!({
            "issue_key": "PROJ-123",
            "transition_id": "31",
            "fields": "{\"resolution\":{\"name\":\"Done\"}}"
        }),
        Some(CRED),
    )
    .await;
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("\"ok\":true"), "body: {body}");
    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "port must be called once: {calls:?}");
    assert_eq!(calls[0].method, "transition_issue");
    assert_eq!(calls[0].fields, Some(fields));
}

#[tokio::test]
async fn transition_fields_invalid_json_is_invalid_input_without_port_call() {
    let fake = Arc::new(FakeJiraApi::new());
    let (status, body) = http_tools_call(
        Arc::clone(&fake),
        "jira_transition_issue",
        serde_json::json!({
            "issue_key": "PROJ-123",
            "transition_id": "31",
            "fields": "not json"
        }),
        Some(CRED),
    )
    .await;
    assert_eq!(status, 200, "body: {body}");
    assert_eq!(error_code(&body), "invalid_input", "body: {body}");
    assert_eq!(fake.call_count(), 0, "invalid fields must not reach port");
}

#[tokio::test]
async fn port_unauthorized_maps_to_structured_code() {
    let fake = Arc::new(FakeJiraApi::failing(JiraError::Unauthorized));
    let (status, body) = http_tools_call(
        Arc::clone(&fake),
        "jira_get_issue",
        serde_json::json!({"issue_key": "PROJ-123"}),
        Some(CRED),
    )
    .await;
    assert_eq!(status, 200, "body: {body}");
    assert_eq!(error_code(&body), "unauthorized", "body: {body}");
    assert_eq!(fake.call_count(), 1);
}
