//! Tich hop layer `observe::meta`: tool call thay `RequestMeta` qua `Caller`,
//! request khong phai `tools/call` di nguyen, body > 1 MiB -> 413.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use rmcp_kit::config::KitConfig;
use rmcp_kit::secret::Secret;
use rmcp_kit::testing::http_call;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

/// Server tra lai `Caller` (user + meta) duoi dang JSON text de test doc.
#[derive(Clone)]
struct MetaServer;

impl ServerHandler for MetaServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::default()
    }

    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, rmcp::ErrorData> {
        let mut result = ListToolsResult::default();
        let schema: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(r#"{"type": "object", "properties": {}}"#).unwrap_or_default();
        result.tools.push(Tool::new(
            "caller_meta",
            "Caller meta",
            std::sync::Arc::new(schema),
        ));
        Ok(result)
    }

    async fn call_tool(
        &self,
        _request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, rmcp::ErrorData> {
        let caller = rmcp_kit::auth::caller_from(&context);
        let meta = caller
            .1
            .as_ref()
            .map(|m| serde_json::to_value(&**m).unwrap_or_default());
        let payload = serde_json::json!({"user": caller.0, "meta": meta});
        Ok(CallToolResponse::from(CallToolResult::success(vec![
            ContentBlock::text(payload.to_string()),
        ])))
    }
}

fn call_body(arguments: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": "caller_meta", "arguments": arguments}
    })
}

/// `result.content[0].text` cua response JSON-RPC (json_response=true).
fn tool_text(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body)
        .unwrap_or_else(|e| panic!("response khong phai JSON: {e}: {body}"));
    v["result"]["content"][0]["text"].as_str().map_or_else(
        || panic!("thieu result.content[0].text: {body}"),
        str::to_owned,
    )
}

fn tool_payload(body: &str) -> serde_json::Value {
    let text = tool_text(body);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("payload khong phai JSON: {e}: {text}"))
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test]
async fn tools_call_carries_meta() {
    let arguments = serde_json::json!({"b": 1, "a": {"d": 1, "c": 2}});
    let (status, body) = http_call(|| MetaServer, call_body(&arguments)).await;
    assert_eq!(status, 200, "body: {body}");
    let payload = tool_payload(&body);
    assert_eq!(payload["user"], serde_json::Value::Null);
    let meta = &payload["meta"];
    let request_id = meta["request_id"]
        .as_str()
        .unwrap_or_else(|| panic!("thieu request_id: {payload}"));
    assert_eq!(request_id.len(), 16);
    assert!(request_id.bytes().all(|b| b.is_ascii_hexdigit()));
    let canonical = r#"{"a":{"c":2,"d":1},"b":1}"#;
    assert_eq!(meta["arg_bytes"].as_u64(), Some(canonical.len() as u64));
    assert_eq!(
        meta["arg_hash"].as_str(),
        Some(&sha256_hex(canonical.as_bytes())[..12])
    );
    // MCP_TRACE_INPUT_UNTIL khong duoc dat trong test -> khong co input.
    assert!(meta["input"].is_null(), "input phai None: {meta}");
}

#[tokio::test]
async fn tools_list_passes_through_unchanged() {
    let (status, body) = http_call(
        || MetaServer,
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}),
    )
    .await;
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("caller_meta"), "thieu caller_meta: {body}");
}

#[tokio::test]
async fn oversized_body_413_with_token() {
    let huge = "x".repeat(1024 * 1024 + 1);
    let (status, body) = http_call(|| MetaServer, call_body(&serde_json::json!({"a": huge}))).await;
    assert_eq!(status, 413, "body: {body}");
    assert!(body.is_empty(), "413 phai body rong: {body}");
}

fn cfg() -> KitConfig {
    KitConfig {
        bind: "127.0.0.1:0".parse().expect("bind hop le"),
        allowed_hosts: vec!["localhost".into()],
        auth: rmcp_kit::config::Auth::Bearer(Arc::new(Secret::for_test("test-token"))),
        max_inflight: 1,
    }
}

/// POST /mcp voi body cho truoc; `auth = None` -> khong co header Authorization.
fn post(body: &str, auth: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("host", "localhost");
    if let Some(token) = auth {
        builder = builder.header("authorization", token);
    }
    builder
        .body(Body::from(body.to_string()))
        .unwrap_or_else(|e| panic!("request hop le: {e:?}"))
}

/// Auth chay truoc meta: body > 1 MiB nhung thieu token -> 401 (khong phai 413).
#[tokio::test]
async fn oversized_body_unauthenticated_401() {
    let ct = tokio_util::sync::CancellationToken::new();
    let app = rmcp_kit::run::router(&cfg(), || MetaServer, &ct);
    let body = call_body(&serde_json::json!({"a": "x".repeat(1024 * 1024 + 1)})).to_string();
    let resp = app
        .oneshot(post(&body, None))
        .await
        .unwrap_or_else(|e| panic!("router phai tra phan ung: {e:?}"));
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}
