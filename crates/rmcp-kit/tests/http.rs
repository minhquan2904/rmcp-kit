use std::sync::Arc;

use axum::{body::Body, extract::Request, http::StatusCode};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use rmcp_kit::config::KitConfig;
use rmcp_kit::run::router;
use rmcp_kit::secret::Secret;
use tower::ServiceExt;

/// Fake server with a single `ping` tool.
#[derive(Clone)]
struct FakeServer;

impl ServerHandler for FakeServer {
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
        result
            .tools
            .push(Tool::new("ping", "Ping", std::sync::Arc::new(schema)));
        Ok(result)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, rmcp::ErrorData> {
        let name = request.name;
        if name == "ping" {
            Ok(CallToolResponse::from(CallToolResult::success(vec![
                ContentBlock::text("pong"),
            ])))
        } else {
            Ok(CallToolResponse::from(CallToolResult::error(vec![
                ContentBlock::text(format!("unknown tool: {name}")),
            ])))
        }
    }
}

fn make_cfg(allowed_hosts: &[&str]) -> (KitConfig, Arc<tempfile::TempDir>) {
    let dir = tempfile::tempdir().expect("test setup");
    let path = dir.path().join("tok");
    std::fs::write(&path, "s3cret\n").expect("test setup");
    let token = Secret::from_file(&path).unwrap_or_else(|e| panic!("test setup: {e:?}"));
    let cfg = KitConfig {
        bind: "127.0.0.1:0"
            .parse()
            .unwrap_or_else(|e| panic!("test setup: {e:?}")),
        allowed_hosts: allowed_hosts
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
        auth: rmcp_kit::config::Auth::Bearer(Arc::new(token)),
        max_inflight: 16,
    };
    (cfg, Arc::new(dir))
}

fn make_req(
    method: axum::http::Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<String>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let body = body.map_or_else(|| Body::from(""), Body::from);
    builder
        .body(body)
        .unwrap_or_else(|e| panic!("test setup: {e:?}"))
}

fn init_body() -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0.1" }
        }
    })
    .to_string()
}

fn tools_call_body() -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": "ping", "arguments": {} }
    })
    .to_string()
}

// 1. GET /healthz không có token → 200, body "ok".
#[tokio::test]
async fn healthz_no_token_200() {
    let (cfg, _dir) = make_cfg(&["localhost"]);
    let ct = tokio_util::sync::CancellationToken::new();
    let r = router(&cfg, || FakeServer, &ct);
    let resp = r
        .oneshot(make_req(axum::http::Method::GET, "/healthz", &[], None))
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024)
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_eq!(body, "ok");
}

// 2. POST /mcp initialize không có token → 401 🔒
#[tokio::test]
async fn mcp_no_token_401() {
    let (cfg, _dir) = make_cfg(&["localhost"]);
    let ct = tokio_util::sync::CancellationToken::new();
    let r = router(&cfg, || FakeServer, &ct);
    let resp = r
        .oneshot(make_req(
            axum::http::Method::POST,
            "/mcp",
            &[("host", "localhost")],
            Some(init_body()),
        ))
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// 3. Có token, Host: localhost → 200.
#[tokio::test]
async fn mcp_with_token_localhost_200() {
    let (cfg, _dir) = make_cfg(&["localhost"]);
    let ct = tokio_util::sync::CancellationToken::new();
    let r = router(&cfg, || FakeServer, &ct);
    let resp = r
        .oneshot(make_req(
            axum::http::Method::POST,
            "/mcp",
            &[("host", "localhost"), ("authorization", "Bearer s3cret")],
            Some(init_body()),
        ))
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_eq!(resp.status(), StatusCode::OK);
}

// 4. Có token, Host: mcp.example.com, allowed_hosts không có → không phải 200 🔒
#[tokio::test]
async fn mcp_wrong_host_not_200() {
    let (cfg, _dir) = make_cfg(&["localhost"]);
    let ct = tokio_util::sync::CancellationToken::new();
    let r = router(&cfg, || FakeServer, &ct);
    let resp = r
        .oneshot(make_req(
            axum::http::Method::POST,
            "/mcp",
            &[
                ("host", "mcp.example.com"),
                ("authorization", "Bearer s3cret"),
            ],
            Some(init_body()),
        ))
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_ne!(resp.status(), StatusCode::OK);
}

// 5. Có token, Host: mcp.example.com, allowed_hosts có → 200.
#[tokio::test]
async fn mcp_wrong_host_allowed_200() {
    let (cfg, _dir) = make_cfg(&["localhost", "mcp.example.com"]);
    let ct = tokio_util::sync::CancellationToken::new();
    let r = router(&cfg, || FakeServer, &ct);
    let resp = r
        .oneshot(make_req(
            axum::http::Method::POST,
            "/mcp",
            &[
                ("host", "mcp.example.com"),
                ("authorization", "Bearer s3cret"),
            ],
            Some(init_body()),
        ))
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_eq!(resp.status(), StatusCode::OK);
}

// 6. Stateless: router A initialize, router B tools/call → 200.
#[tokio::test]
async fn stateless_tool_call_on_fresh_router() {
    let (cfg, _dir) = make_cfg(&["localhost"]);
    // Router A: initialize
    let ct_a = tokio_util::sync::CancellationToken::new();
    let router_a = router(&cfg, || FakeServer, &ct_a);
    let resp_a = router_a
        .oneshot(make_req(
            axum::http::Method::POST,
            "/mcp",
            &[("host", "localhost"), ("authorization", "Bearer s3cret")],
            Some(init_body()),
        ))
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_eq!(resp_a.status(), StatusCode::OK);

    // Router B: tools/call ping thẳng, không header session
    let ct_b = tokio_util::sync::CancellationToken::new();
    let router_b = router(&cfg, || FakeServer, &ct_b);
    let resp_b = router_b
        .oneshot(make_req(
            axum::http::Method::POST,
            "/mcp",
            &[("host", "localhost"), ("authorization", "Bearer s3cret")],
            Some(tools_call_body()),
        ))
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    assert_eq!(resp_b.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp_b.into_body(), 1024 * 1024)
        .await
        .unwrap_or_else(|e| panic!("test setup: {e:?}"));
    let text = String::from_utf8_lossy(&body);
    assert!(
        text.contains("pong"),
        "expected pong in response, got: {text}"
    );
}

// 7. Không phình session: 200 lần initialize → không có Mcp-Session-Id.
#[tokio::test]
async fn no_session_header_on_200_initializes() {
    let (cfg, _dir) = make_cfg(&["localhost"]);
    for i in 0..200 {
        let ct = tokio_util::sync::CancellationToken::new();
        let r = router(&cfg, || FakeServer, &ct);
        let resp = r
            .oneshot(make_req(
                axum::http::Method::POST,
                "/mcp",
                &[("host", "localhost"), ("authorization", "Bearer s3cret")],
                Some(init_body()),
            ))
            .await
            .unwrap_or_else(|e| panic!("test setup: {e:?}"));
        assert_eq!(resp.status(), StatusCode::OK, "init #{i} failed");
        assert!(
            resp.headers().get("mcp-session-id").is_none(),
            "init #{i} has Mcp-Session-Id header — session not disabled"
        );
    }
}
