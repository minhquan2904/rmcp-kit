use std::process::ExitCode;
use std::sync::Arc;

use jira_mcp::config::JiraConfig;
use jira_mcp::infra::http_jira::HttpJira;
use jira_mcp::mcp::JiraMcp;

#[tokio::main]
async fn main() -> ExitCode {
    rmcp_kit::run::main(|| {
        let cfg = JiraConfig::from_env()?;
        let api = Arc::new(HttpJira::new(cfg.base_url, cfg.https_proxy.as_deref())?);
        let read_only = cfg.read_only;
        Ok(move || JiraMcp::new(api.clone(), read_only))
    })
    .await
}
