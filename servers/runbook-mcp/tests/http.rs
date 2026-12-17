// Ca e2e duy nhat: router HTTP that, RunbookMcp<FsStore>,
// POST /mcp tools/list co token + header chuan -> 200, body chua get_runbook.

mod support;

use std::sync::Arc;

use rmcp_kit::testing::http_call;
use runbook_mcp::infra::fs_store::FsStore;
use runbook_mcp::mcp::RunbookMcp;

#[tokio::test]
async fn http_tools_list_200_with_runbook_tools() {
    // Seed vao tempdir: FsStore chi phuc vu file da walk.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    support::write_seed(&root);
    let store = Arc::new(FsStore::new(&root).expect("FsStore::new on seed must succeed"));

    let (status, body) = http_call(
        move || RunbookMcp::new(Arc::clone(&store)),
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
    )
    .await;
    assert_eq!(status, 200, "body: {body}");
    assert!(
        body.contains("get_runbook"),
        "tools/list must list get_runbook: {body}"
    );
}
