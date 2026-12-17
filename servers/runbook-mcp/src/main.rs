use std::process::ExitCode;
use std::sync::Arc;

use runbook_mcp::infra::fs_store::FsStore;
use runbook_mcp::mcp::RunbookMcp;

#[tokio::main]
async fn main() -> ExitCode {
    rmcp_kit::run::main(|| {
        let store = Arc::new(FsStore::from_env()?);
        Ok(move || RunbookMcp::new(store.clone()))
    })
    .await
}
