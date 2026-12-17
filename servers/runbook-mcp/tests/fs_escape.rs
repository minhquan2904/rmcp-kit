use std::os::unix::fs::symlink;
mod support;

use runbook_mcp::domain::error::RunbookError;
use runbook_mcp::domain::models::{Query, RunbookId};
use runbook_mcp::domain::ports::RunbookStore;
use runbook_mcp::infra::fs_store::FsStore;
use serde_json::to_string;

use support::write_seed;

fn secret_outside(dir: &std::path::Path) -> std::path::PathBuf {
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).expect("create outside dir");
    let p = outside.join("secret.md");
    std::fs::write(&p, "TOPSECRET").expect("write secret");
    p
}

/// Serialize ket qua tra ve; khong duoc chua TOPSECRET.
fn assert_no_secret(json: &str, label: &str) {
    assert!(
        !json.contains("TOPSECRET"),
        "{label}: result leaks TOPSECRET"
    );
}

/// search la duong ro de sot nhat: an khoi list nhung van doc noi dung file.
async fn assert_search_clean(store: &FsStore) {
    let q = Query::parse("TOPSECRET").expect("valid query");
    let hits = store
        .search(&q, runbook_mcp::domain::models::Limit::new(Some(50)))
        .await
        .expect("search should succeed");
    assert_no_secret(&to_string(&hits).expect("serialize hits"), "search");
    assert!(
        hits.is_empty(),
        "search must not reach files outside the walk: {hits:?}"
    );
}

fn store_in(root: &std::path::Path) -> FsStore {
    FsStore::new(root).expect("FsStore::new should succeed")
}

/// Ca 1: symlink ra ngoai root.
#[tokio::test]
async fn symlink_outside_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    write_seed(&root);
    let secret = secret_outside(dir.path());

    let x = root.join("x");
    std::fs::create_dir_all(&x).expect("create x");
    let link = x.join("link-runbook.md");
    symlink(&secret, &link).expect("create symlink");

    let store = store_in(&root);

    let list = store.list(None).await.expect("list should succeed");
    let list_json = to_string(&list).expect("serialize list");
    assert_no_secret(&list_json, "list");
    assert_search_clean(&store).await;
    assert!(
        list.iter().all(|s| s.id.as_str() != "x/link-runbook.md"),
        "symlink outside must not be listed"
    );

    let id = RunbookId::parse("x/link-runbook.md").expect("id valid");
    let res = store.get(&id, None).await;
    assert_eq!(res, Err(RunbookError::NotFound), "get must be NotFound");
}

/// Ca 2: symlink trong root chi ra file khac trong root.
#[tokio::test]
async fn symlink_inside_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    write_seed(&root);
    secret_outside(dir.path());

    let y = root.join("y");
    std::fs::create_dir_all(&y).expect("create y");
    let link = y.join("alias-runbook.md");
    let target = root.join("a/deploy-runbook.md");
    symlink(&target, &link).expect("create symlink");

    let store = store_in(&root);

    let list = store.list(None).await.expect("list should succeed");
    let list_json = to_string(&list).expect("serialize list");
    assert_no_secret(&list_json, "list");
    assert_search_clean(&store).await;
    assert!(
        list.iter().all(|s| s.id.as_str() != "y/alias-runbook.md"),
        "symlink inside root must not be listed"
    );

    let id = RunbookId::parse("y/alias-runbook.md").expect("id valid");
    let res = store.get(&id, None).await;
    assert_eq!(res, Err(RunbookError::NotFound), "get must be NotFound");
}

/// Ca 3: thu muc symlink ra ngoai root.
#[tokio::test]
async fn symlinked_dir_outside_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    write_seed(&root);
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("create outside");
    std::fs::write(outside.join("secret.md"), "TOPSECRET").expect("write secret");

    let z = root.join("z");
    symlink(&outside, &z).expect("create dir symlink");

    let store = store_in(&root);

    let list = store.list(None).await.expect("list should succeed");
    let list_json = to_string(&list).expect("serialize list");
    assert_no_secret(&list_json, "list");
    assert_search_clean(&store).await;
    assert!(
        list.iter().all(|s| !s.id.as_str().starts_with("z/")),
        "ids under symlinked dir must not be listed"
    );
}

/// Ca 4: hardlink den file ngoai root.
#[tokio::test]
async fn hardlink_outside_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    write_seed(&root);
    let secret = secret_outside(dir.path());

    let h = root.join("h");
    std::fs::create_dir_all(&h).expect("create h");
    let hl = h.join("hl-runbook.md");
    std::fs::hard_link(&secret, &hl).expect("create hardlink");

    let store = store_in(&root);

    let list = store.list(None).await.expect("list should succeed");
    let list_json = to_string(&list).expect("serialize list");
    assert_no_secret(&list_json, "list");
    assert_search_clean(&store).await;
    assert!(
        list.iter().all(|s| s.id.as_str() != "h/hl-runbook.md"),
        "hardlink must not be listed"
    );

    let id = RunbookId::parse("h/hl-runbook.md").expect("id valid");
    let res = store.get(&id, None).await;
    assert_eq!(res, Err(RunbookError::NotFound), "get must be NotFound");
}

/// Ca 5: file bat dau bang cham.
#[tokio::test]
async fn dotfiles_not_listed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    write_seed(&root);
    secret_outside(dir.path());

    let secrets = root.join(".secrets");
    std::fs::create_dir_all(&secrets).expect("create .secrets");
    std::fs::write(secrets.join("t.md"), "TOPSECRET").expect("write .secrets/t.md");
    std::fs::write(root.join("a/.hidden.md"), "hidden").expect("write a/.hidden.md");

    let store = store_in(&root);

    let list = store.list(None).await.expect("list should succeed");
    let list_json = to_string(&list).expect("serialize list");
    assert_no_secret(&list_json, "list");
    assert_search_clean(&store).await;
    assert!(
        list.iter().all(|s| !s.id.as_str().starts_with(".secrets/")),
        "dot dir files must not be listed"
    );
    assert!(
        !list.iter().any(|s| s.id.as_str() == "a/.hidden.md"),
        "dot file must not be listed"
    );
}

/// Ca 6: file lon > 512 KiB.
#[tokio::test]
async fn large_file_too_large() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    write_seed(&root);
    secret_outside(dir.path());

    let big_size: usize = 600 * 1024;
    let big_path = root.join("big-runbook.md");
    let big: Vec<u8> = vec![b'x'; big_size];
    std::fs::write(&big_path, &big).expect("write big file");

    let store = store_in(&root);

    let list = store.list(None).await.expect("list should succeed");
    let list_json = to_string(&list).expect("serialize list");
    assert_no_secret(&list_json, "list");
    assert_search_clean(&store).await;
    let big_summary = list
        .iter()
        .find(|s| s.id.as_str() == "big-runbook.md")
        .expect("big file must be listed");
    assert_eq!(
        big_summary.bytes,
        u64::try_from(big_size).unwrap(),
        "bytes must be exact"
    );

    let id = RunbookId::parse("big-runbook.md").expect("id valid");
    let res = store.get(&id, None).await;
    assert_eq!(
        res,
        Err(RunbookError::TooLarge),
        "get on large file must be TooLarge"
    );

    let q = Query::parse("x").expect("valid query");
    let hits = store
        .search(&q, runbook_mcp::domain::models::Limit::new(None))
        .await
        .expect("search should succeed");
    let hits_json = to_string(&hits).expect("serialize hits");
    assert_no_secret(&hits_json, "search");
    assert!(
        hits.iter().all(|h| h.id.as_str() != "big-runbook.md"),
        "search must not return hits from large file"
    );
}

/// Ca 7: file nam quan tran sau.
#[tokio::test]
async fn too_deep_not_listed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    write_seed(&root);
    secret_outside(dir.path());

    let deep = root.join("1/2/3/4/5/6/7/8/9");
    std::fs::create_dir_all(&deep).expect("create deep dirs");
    std::fs::write(deep.join("deep-runbook.md"), "deep").expect("write deep file");

    let store = store_in(&root);

    let list = store.list(None).await.expect("list should succeed");
    let list_json = to_string(&list).expect("serialize list");
    assert_no_secret(&list_json, "list");
    assert_search_clean(&store).await;
    assert!(
        !list
            .iter()
            .any(|s| s.id.as_str() == "1/2/3/4/5/6/7/8/9/deep-runbook.md"),
        "file deeper than MAX_DEPTH must not be listed"
    );
}

/// Ca 8: khong co file .md nao.
#[tokio::test]
async fn no_md_files_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).expect("create root");
    std::fs::write(root.join("x.txt"), "not md").expect("write x.txt");

    let res = FsStore::new(&root);
    assert!(res.is_err(), "FsStore::new must fail with no .md files");
    let msg = match res {
        Err(e) => e.to_string(),
        Ok(_) => unreachable!("res must be Err"),
    };
    assert!(
        msg.contains("RUNBOOK_ROOT"),
        "error must mention RUNBOOK_ROOT, got: {msg}"
    );
}
