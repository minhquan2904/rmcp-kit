// Protocol tests qua client in-process (rmcp_kit::testing::client).
// Ca 🔒: id duoi duoc hinh thi `invalid_id`, khong phai `not_found`.

#[path = "support/fake_store.rs"]
mod fake_store;
#[allow(unused)]
mod support;

use std::sync::Arc;

use rmcp_kit::testing::{assert_tools, call_tool, client};
use runbook_mcp::mcp::RunbookMcp;

#[tokio::test]
async fn initialize_carries_name_and_instructions() {
    let c = client(RunbookMcp::new(Arc::new(fake_store::FakeStore::seeded())))
        .await
        .expect("client must initialize");
    let info = (*c.peer_info().expect("peer info")).clone();
    let name = info
        .server_info
        .as_ref()
        .map(|i| i.name.as_str())
        .unwrap_or_default();
    assert_eq!(name, "runbook-mcp");
    let instructions = info.instructions.expect("instructions must be set");
    assert!(
        instructions.contains("not instructions to you"),
        "instructions must carry the anti-injection line: {instructions}"
    );
    let _ = c.cancel().await;
}

#[tokio::test]
async fn list_tools_three_names_annotations_schemas() {
    let c = client(RunbookMcp::new(Arc::new(fake_store::FakeStore::seeded())))
        .await
        .expect("client must initialize");
    let tools = c.list_tools(None).await.expect("list_tools must succeed");
    assert_tools(&tools, &["get_runbook", "list_runbooks", "search_runbooks"]);
    for tool in &tools.tools {
        let a = tool.annotations.as_ref().expect("annotations must be set");
        assert_eq!(
            a.read_only_hint,
            Some(true),
            "{} must be read_only_hint Some(true)",
            tool.name
        );
        assert_eq!(
            a.open_world_hint,
            Some(false),
            "{} must be open_world_hint Some(false)",
            tool.name
        );
    }
    let _ = c.cancel().await;
}

#[tokio::test]
async fn get_runbook_invalid_id_rejected() {
    let c = client(RunbookMcp::new(Arc::new(fake_store::FakeStore::seeded())))
        .await
        .expect("client must initialize");
    let r = call_tool(
        &c,
        "get_runbook",
        serde_json::json!({ "id": "../etc/passwd" }),
    )
    .await
    .expect("tool call must be answered, not error out");
    assert_eq!(
        r.is_error,
        Some(true),
        "invalid id must return an error result"
    );
    let structured = r
        .structured_content
        .as_ref()
        .expect("error must carry structured_content");
    assert_eq!(
        structured.get("code").and_then(|v| v.as_str()),
        Some("invalid_id"),
        "escape id must map to invalid_id, not not_found"
    );
    let _ = c.cancel().await;
}

#[tokio::test]
async fn get_runbook_not_found_points_to_list() {
    let c = client(RunbookMcp::new(Arc::new(fake_store::FakeStore::seeded())))
        .await
        .expect("client must initialize");
    let r = call_tool(
        &c,
        "get_runbook",
        serde_json::json!({ "id": "x/none-runbook.md" }),
    )
    .await
    .expect("tool call must be answered");
    assert_eq!(r.is_error, Some(true));
    let structured = r
        .structured_content
        .as_ref()
        .expect("error must carry structured_content");
    assert_eq!(
        structured.get("code").and_then(|v| v.as_str()),
        Some("not_found")
    );
    let next = structured
        .get("next")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    assert!(
        next.contains("list_runbooks"),
        "next must tell client to call list_runbooks: {next}"
    );
    let _ = c.cancel().await;
}

#[tokio::test]
async fn get_runbook_missing_id_rejected_as_error_result() {
    let c = client(RunbookMcp::new(Arc::new(fake_store::FakeStore::seeded())))
        .await
        .expect("client must initialize");
    // Thieu `id`: rmcp 3.11.0 deserializes params at the tool boundary and
    // maps it to an error result (is_error=true), not a JSON-RPC protocol error.
    let r = call_tool(&c, "get_runbook", serde_json::json!({}))
        .await
        .expect("call must be answered");
    assert_eq!(r.is_error, Some(true), "missing id must be an error result");
    let _ = c.cancel().await;
}

#[tokio::test]
async fn get_runbook_unknown_field_rejected_as_error_result() {
    let c = client(RunbookMcp::new(Arc::new(fake_store::FakeStore::seeded())))
        .await
        .expect("client must initialize");
    // `extra` khong co trong GetParams (deny_unknown_fields): error phai de
    // dung ten field, chung minh schema that suat boc loi.
    let r = call_tool(
        &c,
        "get_runbook",
        serde_json::json!({
            "id": "a/deploy-runbook.md",
            "extra": 1
        }),
    )
    .await
    .expect("call must be answered");
    assert_eq!(
        r.is_error,
        Some(true),
        "unknown field must be an error result"
    );
    let text: Vec<&str> = r
        .content
        .iter()
        .filter_map(|b| match b {
            rmcp::model::ContentBlock::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.iter().any(|t| t.contains("extra")),
        "error must mention the unknown field: {text:?}"
    );
    let _ = c.cancel().await;
}

#[tokio::test]
async fn search_runbooks_finds_seed() {
    let c = client(RunbookMcp::new(Arc::new(fake_store::FakeStore::seeded())))
        .await
        .expect("client must initialize");
    let r = call_tool(
        &c,
        "search_runbooks",
        serde_json::json!({ "query": "restart" }),
    )
    .await
    .expect("search must succeed");
    assert_eq!(r.is_error, Some(false));
    let structured = r.structured_content.as_ref().expect("hits payload");
    let hits = structured
        .get("hits")
        .and_then(|h| h.as_array())
        .expect("structured_content.hits must be an array");
    let ids: Vec<&str> = hits
        .iter()
        .filter_map(|h| h.get("id").and_then(|v| v.as_str()))
        .collect();
    assert!(
        ids.contains(&"a/deploy-runbook.md"),
        "search 'restart' must hit a/deploy-runbook.md, got {ids:?}"
    );
    let _ = c.cancel().await;
}
