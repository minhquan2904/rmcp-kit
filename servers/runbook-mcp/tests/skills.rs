// Skills served over MCP from skills/ (rmcp feature `skills-fs`).

#[path = "support/fake_store.rs"]
mod fake_store;
#[allow(unused)]
mod support;

use std::sync::Arc;

use fake_store::FakeStore;
use rmcp::handler::server::skill_catalog::SkillCatalog;
use rmcp::model::{ReadResourceRequestParams, ResourceContents, Skill};
use rmcp_kit::testing::client;
use runbook_mcp::mcp::RunbookMcp;

const SKILL_URI: &str = "skill://runbooks/SKILL.md";

fn catalog() -> Arc<SkillCatalog> {
    let dir = format!("{}/skills", env!("CARGO_MANIFEST_DIR"));
    Arc::new(SkillCatalog::from_dir(&dir).expect("skills dir must exist"))
}

fn server() -> RunbookMcp<FakeStore> {
    RunbookMcp::new(Arc::new(FakeStore::seeded())).with_skills(catalog())
}

#[test]
fn catalog_has_one_skill_named_runbooks() {
    let names: Vec<String> = catalog()
        .list_skills()
        .skills
        .iter()
        .map(|s: &Skill| s.name().to_owned())
        .collect();
    assert_eq!(names, vec!["runbooks"]);
}

#[tokio::test]
async fn skill_is_listed_and_readable_as_resource() {
    let c = client(server()).await.expect("client must initialize");
    let listed = c.list_resources(None).await.expect("list_resources");
    assert!(listed.resources.iter().any(|r| r.uri == SKILL_URI));

    let read = c
        .read_resource(ReadResourceRequestParams::new(SKILL_URI))
        .await
        .expect("read_resource");
    let text = read
        .contents
        .iter()
        .find_map(|c| match c {
            ResourceContents::TextResourceContents { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .expect("text content");
    assert!(text.contains("# Using runbooks"), "got: {text:.200}");
    let _ = c.cancel().await;
}

#[tokio::test]
async fn instructions_point_to_the_skill() {
    let c = client(server()).await.expect("client must initialize");
    let info = c.peer_info().expect("peer info");
    let instructions = info.instructions.clone().expect("instructions");
    assert!(instructions.contains(SKILL_URI), "got: {instructions}");
    let _ = c.cancel().await;
}

#[tokio::test]
async fn without_skills_nothing_is_listed() {
    let c = client(RunbookMcp::new(Arc::new(FakeStore::seeded())))
        .await
        .expect("client must initialize");
    let listed = c.list_resources(None).await.expect("list_resources");
    assert!(listed.resources.is_empty());
    let _ = c.cancel().await;
}
