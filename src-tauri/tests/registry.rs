//! Registry integration tests against a throwaway SQLite file.
//!
//! Covers MVP acceptance criteria exercisable without the runtime:
//!   AC-01 (editor save/restore), AC-02 (versioning), AC-03 (dependency pinning),
//!   plus optimistic-concurrency conflict and publish-blocking validation.

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::{db, registry, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("astest")));
    db::init_pool(&path).await.expect("init pool")
}

fn set(body: &mut Value, k: &str, v: Value) {
    body.as_object_mut().unwrap().insert(k.to_string(), v);
}

// Issue #1: MCP is its own resource kind. A stdio server needs a command; an
// http server needs a url; missing either blocks publish.
#[tokio::test]
async fn mcp_server_validation_and_publish() {
    let pool = fresh_pool().await;
    let d = registry::create(&pool, ResourceKind::Mcp, "Filesystem").await.unwrap();

    // Default template is stdio with an empty command → publish blocked.
    let err = registry::publish(&pool, &d.id).await.unwrap_err();
    assert_eq!(err.code, agent_studio_lib::error::ErrorCode::Unprocessable);

    // Fill in a command → publishes.
    let mut body = d.body.clone();
    set(&mut body, "command", json!("npx"));
    set(&mut body, "args", json!(["-y", "@modelcontextprotocol/server-filesystem"]));
    registry::save_draft(&pool, &d.id, d.revision, body).await.unwrap();
    let pr = registry::publish(&pool, &d.id).await.unwrap();
    assert_eq!(pr.version, "1.0.0");

    // MCP servers list separately from tools.
    let mcp = registry::list(&pool, Some(ResourceKind::Mcp), None, None).await.unwrap();
    let tools = registry::list(&pool, Some(ResourceKind::Tool), None, None).await.unwrap();
    assert_eq!(mcp.len(), 1);
    assert_eq!(tools.len(), 0);
}

// Issue #1: a tool can carry attached files, preserved through publish.
#[tokio::test]
async fn tool_files_persist_through_publish() {
    let pool = fresh_pool().await;
    let d = registry::create(&pool, ResourceKind::Tool, "run_script").await.unwrap();
    let mut body = d.body.clone();
    set(&mut body, "files", json!([{ "artifactId": "art_1", "path": "impl.py", "mimeType": "text/x-python" }]));
    registry::save_draft(&pool, &d.id, d.revision, body).await.unwrap();
    registry::publish(&pool, &d.id).await.unwrap();

    let reopened = registry::get(&pool, &d.id).await.unwrap();
    let files = reopened.body.pointer("/files").unwrap().as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].pointer("/path").unwrap().as_str().unwrap(), "impl.py");
}

// Deleting a referenced resource disables its dependents (broken), and
// dependents() reports the interconnection before deletion.
#[tokio::test]
async fn delete_disables_dependents() {
    let pool = fresh_pool().await;
    let (model_id, model_ver) = publish_model(&pool).await;

    // A skill, published, then an agent that references the model + skill.
    let skill = registry::create(&pool, ResourceKind::Skill, "Extract").await.unwrap();
    registry::publish(&pool, &skill.id).await.unwrap();

    let agent = registry::create(&pool, ResourceKind::Agent, "Analyst").await.unwrap();
    let mut body = agent.body.clone();
    set(&mut body, "objective", json!("do"));
    set(&mut body, "instructions", json!("do it"));
    set(&mut body, "model", json!({ "profileId": model_id, "version": model_ver }));
    set(&mut body, "skills", json!([{ "id": skill.id, "version": "1.0.0", "activation": "always" }]));
    registry::save_draft(&pool, &agent.id, agent.revision, body).await.unwrap();

    // Agent is healthy before deletion.
    assert!(registry::health(&pool, &agent.id).await.unwrap().ok);

    // The skill reports the agent as a dependent.
    let deps = registry::dependents(&pool, &skill.id).await.unwrap();
    assert!(deps.iter().any(|d| d.id == agent.id), "agent should be a dependent of the skill");

    // Delete the skill → the agent becomes broken, flagging the missing skill.
    registry::delete(&pool, &skill.id).await.unwrap();
    let report = registry::health(&pool, &agent.id).await.unwrap();
    assert!(!report.ok);
    assert_eq!(report.missing.len(), 1);
    assert_eq!(report.missing[0].id, skill.id);
    assert_eq!(report.missing[0].rel, "skill");

    // The list marks the agent broken.
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    assert!(agents.iter().find(|a| a.id == agent.id).unwrap().broken);

    // Publishing the broken agent is blocked (dependency resolution fails).
    assert!(registry::publish(&pool, &agent.id).await.is_err());

    // Fixing it (removing the dangling skill ref) restores health.
    let mut fixed = registry::get(&pool, &agent.id).await.unwrap().body;
    set(&mut fixed, "skills", json!([]));
    registry::save_draft(&pool, &agent.id, 2, fixed).await.unwrap();
    assert!(registry::health(&pool, &agent.id).await.unwrap().ok);
}

/// Publish a fake model profile and return (id, version).
async fn publish_model(pool: &SqlitePool) -> (String, String) {
    let d = registry::create(pool, ResourceKind::Model, "Test Model").await.unwrap();
    let mut body = d.body.clone();
    set(&mut body, "modelId", json!("fake-structured"));
    registry::save_draft(pool, &d.id, d.revision, body).await.unwrap();
    let pr = registry::publish(pool, &d.id).await.unwrap();
    (d.id, pr.version)
}

#[tokio::test]
async fn create_save_restore_preserves_body() {
    let pool = fresh_pool().await;
    let d = registry::create(&pool, ResourceKind::Agent, "My Agent").await.unwrap();
    let mut body = d.body.clone();
    set(&mut body, "objective", json!("do the thing"));
    let rev = registry::save_draft(&pool, &d.id, d.revision, body).await.unwrap();
    assert_eq!(rev, d.revision + 1);

    // Reopening restores exact config (AC-01).
    let reopened = registry::get(&pool, &d.id).await.unwrap();
    assert_eq!(reopened.body.get("objective").unwrap(), "do the thing");
    assert_eq!(reopened.revision, rev);
}

#[tokio::test]
async fn optimistic_concurrency_conflict() {
    let pool = fresh_pool().await;
    let d = registry::create(&pool, ResourceKind::Model, "M").await.unwrap();
    // Saving against a stale revision must conflict.
    let err = registry::save_draft(&pool, &d.id, 999, d.body.clone()).await.unwrap_err();
    assert_eq!(err.code, agent_studio_lib::error::ErrorCode::Conflict);
}

#[tokio::test]
async fn publish_blocks_on_validation_error() {
    let pool = fresh_pool().await;
    // Model with an empty modelId fails validation → publish rejected.
    let d = registry::create(&pool, ResourceKind::Model, "Bad Model").await.unwrap();
    let err = registry::publish(&pool, &d.id).await.unwrap_err();
    assert_eq!(err.code, agent_studio_lib::error::ErrorCode::Unprocessable);
    assert!(err.field_errors.unwrap().iter().any(|f| f.path == "/modelId"));
}

#[tokio::test]
async fn versioning_bumps_minor() {
    let pool = fresh_pool().await;
    let (_mid, _mv) = publish_model(&pool).await;

    // Re-publishing after an edit produces a new snapshot (AC-02).
    let d = registry::create(&pool, ResourceKind::Tool, "read_x").await.unwrap();
    let v1 = registry::publish(&pool, &d.id).await.unwrap();
    assert_eq!(v1.version, "1.0.0");

    // Editing a published resource creates a fresh draft, then republishes.
    let reopened = registry::get(&pool, &d.id).await.unwrap();
    assert_eq!(reopened.revision, 0, "no draft until first edit");
    let mut body = reopened.body.clone();
    set(&mut body, "description", json!("changed"));
    registry::save_draft(&pool, &d.id, 0, body).await.unwrap();
    let v2 = registry::publish(&pool, &d.id).await.unwrap();
    assert_eq!(v2.version, "1.1.0");
    assert_ne!(v1.content_hash, v2.content_hash);

    let versions = registry::list_versions(&pool, &d.id).await.unwrap();
    assert_eq!(versions.len(), 2);
}

#[tokio::test]
async fn first_run_seed_is_consistent() {
    let pool = fresh_pool().await;
    agent_studio_lib::seed::seed_if_empty(&pool).await.unwrap();
    // Idempotent: a second call is a no-op.
    agent_studio_lib::seed::seed_if_empty(&pool).await.unwrap();

    let models = registry::list(&pool, Some(ResourceKind::Model), None, None).await.unwrap();
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    let knowledge = registry::list(&pool, Some(ResourceKind::Knowledge), None, None).await.unwrap();
    let workflows = registry::list(&pool, Some(ResourceKind::Workflow), None, None).await.unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].status, "published");
    assert_eq!(knowledge.len(), 1);
    assert_eq!(workflows.len(), 1);
    // Two agents: a published Summarizer and the Document Analyst draft.
    assert_eq!(agents.len(), 2);
    let analyst = agents.iter().find(|a| a.has_draft).expect("a draft agent");
    assert_eq!(analyst.status, "draft");

    // The draft agent publishes cleanly against all seeded dependencies
    // (model, skill, tool, evaluator, knowledge).
    registry::publish(&pool, &analyst.id).await.unwrap();
}

#[tokio::test]
async fn agent_publish_pins_dependencies() {
    let pool = fresh_pool().await;
    let (model_id, model_ver) = publish_model(&pool).await;

    let agent = registry::create(&pool, ResourceKind::Agent, "Analyst").await.unwrap();
    let mut body = agent.body.clone();
    set(&mut body, "objective", json!("analyze"));
    set(&mut body, "instructions", json!("do it"));

    // Referencing an UNPUBLISHED model must fail dependency resolution (AC-03).
    set(&mut body, "model", json!({ "profileId": "model_missing", "version": null }));
    registry::save_draft(&pool, &agent.id, agent.revision, body.clone()).await.unwrap();
    let err = registry::publish(&pool, &agent.id).await.unwrap_err();
    assert_eq!(err.code, agent_studio_lib::error::ErrorCode::Unprocessable);

    // Point at the real published model (version omitted → pin latest).
    set(&mut body, "model", json!({ "profileId": model_id, "version": null }));
    registry::save_draft(&pool, &agent.id, 2, body).await.unwrap();
    let pr = registry::publish(&pool, &agent.id).await.unwrap();
    assert_eq!(pr.version, "1.0.0");

    // The published snapshot pinned the resolved model version.
    let published = registry::get(&pool, &agent.id).await.unwrap();
    assert_eq!(
        published.body.pointer("/model/version").unwrap(),
        &json!(model_ver)
    );
}
