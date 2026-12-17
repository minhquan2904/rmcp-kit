use rmcp::ServiceExt;
use tower::ServiceExt as _;

/// Client in-process qua tokio::io::duplex(64 * 1024): server.serve(a) và ().serve(b).
pub async fn client<S: rmcp::ServerHandler>(
    server: S,
) -> anyhow::Result<rmcp::service::RunningService<rmcp::RoleClient, ()>> {
    let (a, b) = tokio::io::duplex(64 * 1024);
    // Server phải chạy song song: serve() chờ initialize từ client. Giữ RunningService tới khi client đóng.
    tokio::spawn(async move {
        if let Ok(running) = server.serve(a).await {
            let _ = running.waiting().await;
        }
    });
    Ok(().serve(b).await?)
}

/// Token http_call gui.
pub const TEST_TOKEN: &str = "test-token";

/// Goi tool qua client in-process; args la JSON object (rmcp::model::object).
pub async fn call_tool(
    c: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    name: &'static str,
    args: serde_json::Value,
) -> anyhow::Result<rmcp::model::CallToolResult> {
    // Khong phai object -> loi ngay, khong ngam doi thanh {} (che bug cua test).
    let args_map = match args {
        serde_json::Value::Object(m) => m,
        other => anyhow::bail!("call_tool: args phai la JSON object, nhan {other}"),
    };
    c.call_tool(rmcp::model::CallToolRequestParams::new(name).with_arguments(args_map))
        .await
        .map_err(anyhow::Error::from)
}

/// tools/list co DUNG `names` (dung thu tu rmcp tra), moi tool co annotations (panic "thieu annotations"),
/// moi field trong input_schema.properties co "description".
pub fn assert_tools(tools: &rmcp::model::ListToolsResult, names: &[&str]) {
    let got: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(got, names, "ten tool khong khop");
    for t in &tools.tools {
        assert!(t.annotations.is_some(), "tool {} thieu annotations", t.name);
        let schema = serde_json::Value::Object((*t.input_schema).clone());
        if let Some(obj) = schema.as_object()
            && let Some(props) = obj.get("properties").and_then(|v| v.as_object())
        {
            for (field, value) in props {
                assert!(
                    value.get("description").and_then(|d| d.as_str()).is_some(),
                    "tool {} field {} thieu description",
                    t.name,
                    field
                );
            }
        }
    }
}

/// POST /mcp qua run::router THAT (auth + allowed_hosts + limit), cfg: bind 127.0.0.1:0,
/// token Secret::for_test(TEST_TOKEN), allowed_hosts ["localhost"], max_inflight 1.
/// Header: content-type application/json, accept "application/json, text/event-stream",
/// host localhost, authorization "Bearer test-token". Tra (status u16, body String).
pub async fn http_call<S, F>(factory: F, body: serde_json::Value) -> (u16, String)
where
    S: rmcp::ServerHandler,
    F: Fn() -> S + Send + Sync + Clone + 'static,
{
    let cfg = crate::config::KitConfig {
        bind: "127.0.0.1:0".parse().expect("bind 127.0.0.1:0 phai hop le"),
        allowed_hosts: vec!["localhost".into()],
        auth: crate::config::Auth::Bearer(std::sync::Arc::new(crate::secret::Secret::for_test(
            TEST_TOKEN,
        ))),
        max_inflight: 1,
    };
    let ct = tokio_util::sync::CancellationToken::new();
    let app = crate::run::router(&cfg, factory, &ct);
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("host", "localhost")
        .header("authorization", format!("Bearer {TEST_TOKEN}"))
        .body(axum::body::Body::from(body.to_string()))
        .expect("request hop le");
    let (parts, body) = app
        .oneshot(req)
        .await
        .expect("router phai tra phan ung")
        .into_parts();
    let status = parts.status.as_u16();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.expect("doc body");
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// Duyệt <manifest_dir>/src/domain/**/*.rs, panic (in file:dòng) nếu dòng nào chứa một trong:
/// "rmcp", "axum", "tokio::fs", "std::fs", "crate::infra", "crate::mcp", "reqwest".
pub fn assert_layering(manifest_dir: &str) {
    let domain_dir = std::path::Path::new(manifest_dir).join("src/domain");
    // Sai đường dẫn mà trả về im lặng thì rào luôn "xanh": bắt buộc có src/domain.
    assert!(
        domain_dir.is_dir(),
        "assert_layering: khong co {}",
        domain_dir.display()
    );
    let forbidden = [
        // "rmcp::" chu khong phai "rmcp": rmcp_kit (ToolFailure) duoc phep trong domain.
        "rmcp::",
        "axum",
        "tokio::fs",
        "std::fs",
        "crate::infra",
        "crate::mcp",
        "reqwest",
    ];
    let mut stack = vec![domain_dir];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("read_dir: {e:?}"));
        for entry in entries {
            let path = entry.unwrap_or_else(|e| panic!("entry: {e:?}")).path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let content = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read: {e:?}"));
            let hit = content
                .lines()
                .enumerate()
                .find(|(_, line)| forbidden.iter().any(|k| line.contains(k)));
            if let Some((n, line)) = hit {
                panic!("{}:{}: {}", path.display(), n + 1, line.trim());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{assert_tools, client, http_call};
    use rmcp::model::{ListToolsResult, ServerConfig, Tool};
    use rmcp::service::RequestContext;
    use rmcp::{RoleServer, ServerHandler};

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
    }

    #[tokio::test]
    async fn test_client_list_tools_has_ping() -> anyhow::Result<()> {
        let c = client(FakeServer).await?;
        let tools = c.list_tools(None).await?;
        let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
        assert!(names.contains(&"ping"), "thieu ping: {names:?}");
        c.cancel().await?;
        Ok(())
    }

    #[tokio::test]
    async fn http_call_tools_list_200() {
        let (status, body) = http_call(
            || FakeServer,
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
        )
        .await;
        assert_eq!(status, 200);
        assert!(body.contains("ping"), "thieu ping: {body}");
    }

    #[tokio::test]
    #[should_panic(expected = "thieu annotations")]
    async fn assert_tools_rejects_missing_annotations() {
        let c = client(FakeServer).await.expect("client setup");
        let tools = c.list_tools(None).await.expect("list_tools");
        assert_tools(&tools, &["ping"]);
        let _ = c.cancel().await;
    }
}
