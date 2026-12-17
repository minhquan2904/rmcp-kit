mod support;
// Chi contract.rs dung FakeStore; khai bao o day de crate test khac (fs_escape) khong bi dead_code.
#[path = "support/fake_store.rs"]
mod fake_store;

use fake_store::FakeStore;
use runbook_mcp::domain::error::RunbookError;
use runbook_mcp::domain::models::{Limit, Query, RunbookId};
use runbook_mcp::domain::ports::RunbookStore;

pub async fn suite<S: RunbookStore>(store: S) {
    let list = store.list(None).await.expect("list should succeed");
    assert_eq!(list.len(), 3, "list(None) must return 3 elements");
    let ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["a/deploy-runbook.md", "b/RUNBOOK-db.md", "c/ops-runbook.md"],
        "list must be ordered by id"
    );
    let titles: Vec<&str> = list.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Deploy", "DB", "ops-runbook"],
        "title: '# ' dau tien, khong co -> ten file bo .md"
    );

    let filtered = store
        .list(Some("DEPLOY"))
        .await
        .expect("filtered list should succeed");
    assert_eq!(filtered.len(), 1, "filter DEPLOY must match exactly 1");
    assert_eq!(
        filtered[0].id.as_str(),
        "a/deploy-runbook.md",
        "filter must match on id"
    );

    let a = RunbookId::parse("a/deploy-runbook.md").expect("seed id must be valid");

    let full = store.get(&a, None).await.expect("get should succeed");
    assert!(!full.body.is_empty(), "body must be non-empty");
    assert!(
        full.headings.iter().any(|h| h == "Rollback"),
        "headings must contain Rollback"
    );

    let sec = store
        .get(&a, Some("rollback"))
        .await
        .expect("section get should succeed");
    assert!(
        sec.body.starts_with("## Rollback"),
        "section body must start with the heading line"
    );
    assert!(
        !sec.body.contains("## Next"),
        "section must stop before the next heading"
    );

    let missing = store.get(&a, Some("zzz")).await;
    assert_eq!(missing, Err(RunbookError::SectionNotFound));

    let none_id = RunbookId::parse("x/none-runbook.md").expect("test id must be valid");
    let not_found = store.get(&none_id, None).await;
    assert_eq!(
        not_found,
        Err(RunbookError::NotFound),
        "valid but absent id must be NotFound"
    );

    let hits = store
        .search(
            &Query::parse("RESTART").expect("valid query"),
            Limit::new(Some(1)),
        )
        .await
        .expect("search should succeed");
    assert_eq!(
        hits.len(),
        1,
        "search RESTART with limit 1 must return 1 hit"
    );
    assert_eq!(
        hits[0].id.as_str(),
        "a/deploy-runbook.md",
        "hit must be in a/deploy-runbook.md"
    );
    assert!(hits[0].line >= 1, "line starts at 1");
    assert!(
        hits[0].snippet.chars().count() <= 200,
        "snippet must be at most 200 chars"
    );

    let empty = store
        .search(
            &Query::parse("khongco").expect("valid query"),
            Limit::new(None),
        )
        .await
        .expect("empty search should succeed");
    assert!(empty.is_empty(), "no match must yield an empty vec");
}

#[tokio::test]
async fn fake() {
    suite(FakeStore::seeded()).await;
}

#[tokio::test]
async fn fs() {
    let dir = tempfile::tempdir().expect("tempdir");
    support::write_seed(dir.path());
    let store = runbook_mcp::infra::fs_store::FsStore::new(dir.path())
        .expect("FsStore::new should succeed");
    suite(store).await;
}

#[test]
fn layering() {
    rmcp_kit::testing::assert_layering(env!("CARGO_MANIFEST_DIR"));
}
