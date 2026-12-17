//! Minimal MCP server built with rmcp-kit: one `greet` tool.
//!
//! stdio: `cargo run -p rmcp-kit --example hello -- --stdio`
//! HTTP:  `MCP_TOKEN_FILE=/path/to/token MCP_ALLOWED_HOSTS=localhost cargo run -p rmcp-kit --example hello`

use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, schemars, tool, tool_handler, tool_router};
use rmcp_kit::ToolFailure;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct GreetParams {
    /// Who to greet.
    name: String,
}

/// Domain error: a stable `code` the model can rely on, plus a human message.
struct EmptyName;

impl ToolFailure for EmptyName {
    fn code(&self) -> &'static str {
        "empty_name"
    }
    fn message(&self) -> String {
        "name must not be empty".into()
    }
}

#[derive(Clone)]
struct Hello {
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl Hello {
    fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    #[tool(description = "Say hello to someone.")]
    async fn greet(
        &self,
        Parameters(p): Parameters<GreetParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        // `call` measures the call, logs it with the caller and maps `EmptyName` to a tool error.
        rmcp_kit::telemetry::call("greet", &ctx, "", async {
            if p.name.trim().is_empty() {
                return Err(EmptyName);
            }
            Ok(serde_json::json!({ "greeting": format!("Hello, {}!", p.name) }))
        })
        .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Hello {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("hello", env!("CARGO_PKG_VERSION")))
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    // Build shared state once here (clients, config); the closure makes one server per session.
    rmcp_kit::run::main(|| Ok(Hello::new)).await
}
