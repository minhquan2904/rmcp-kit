use std::process::ExitCode;
use std::sync::Arc;

use rmcp::handler::server::skill_catalog::SkillCatalog;
use runbook_mcp::infra::fs_store::FsStore;
use runbook_mcp::mcp::RunbookMcp;

#[tokio::main]
async fn main() -> ExitCode {
    rmcp_kit::run::main(|| {
        let store = Arc::new(FsStore::from_env()?);
        // Skills (SKILL.md folders) are served from SKILLS_DIR; the Docker image puts them in /app/skills.
        let skills_dir = std::env::var("SKILLS_DIR").unwrap_or_else(|_| "/app/skills".to_owned());
        let skills = Arc::new(SkillCatalog::from_dir(&skills_dir)?);
        if skills.list_skills().skills.is_empty() {
            anyhow::bail!("no skills found in {skills_dir}");
        }
        Ok(move || RunbookMcp::new(store.clone()).with_skills(skills.clone()))
    })
    .await
}
