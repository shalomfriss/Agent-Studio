//! Export generators against the seeded resources.

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::{db, export, registry, seed, util};
use sqlx::SqlitePool;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("export")));
    db::init_pool(&path).await.unwrap()
}

#[tokio::test]
async fn exports_agent_as_google_adk_and_langchain() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    // The seeded "Document Analyst" grants the read_document tool.
    let agent = agents.iter().find(|a| a.name == "Document Analyst").expect("seeded agent");

    let adk = export::export(&pool, &agent.id, "google_adk").await.unwrap();
    assert_eq!(adk.language, "python");
    assert!(adk.filename.ends_with("_adk_agent.py"));
    assert!(adk.content.contains("from google.adk.agents import Agent"));
    assert!(adk.content.contains("root_agent = Agent("));
    // The seeded Document Analyst grants read_document → a tool stub.
    assert!(adk.content.contains("def read_document("));

    let lc = export::export(&pool, &agent.id, "langchain").await.unwrap();
    assert!(lc.content.contains("create_react_agent("));
    assert!(lc.content.contains("@tool"));

    let j = export::export(&pool, &agent.id, "json").await.unwrap();
    assert_eq!(j.language, "json");
    assert!(j.content.contains("\"instructions\""));
}

#[tokio::test]
async fn exports_skill_as_markdown() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let skill = &registry::list(&pool, Some(ResourceKind::Skill), None, None).await.unwrap()[0];

    let md = export::export(&pool, &skill.id, "skill_md").await.unwrap();
    assert_eq!(md.language, "markdown");
    assert!(md.filename.ends_with(".SKILL.md"));
    assert!(md.content.starts_with("---\n"));
    assert!(md.content.contains("activation:"));
}

#[tokio::test]
async fn rejects_unsupported_combo() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let skill = &registry::list(&pool, Some(ResourceKind::Skill), None, None).await.unwrap()[0];
    assert!(export::export(&pool, &skill.id, "google_adk").await.is_err());
}
