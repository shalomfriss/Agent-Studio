//! Switch the user's workspace to REAL models: connect the local codex CLI as
//! the active (default) provider so every agent is portable to it, and point the
//! shared model profile at codex. No fake. Run with the app closed:
//!   APP_DB=... cargo test --test use_real_models -- --ignored --nocapture --test-threads=1

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::runtime::approvals::ApprovalRegistry;
use agent_studio_lib::runtime::{self, store, RunControl, RunDeps, RunParams};
use agent_studio_lib::{db, provider_connections, registry, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;

const MODEL_PROFILE: &str = "model_ee28ea212cb2";

async fn run_agent(pool: &SqlitePool, id: &str, name: &str) {
    let body = registry::get(pool, id).await.unwrap().body;
    let run_id = util::new_id("run");
    let usage = runtime::initial_usage(&body);
    let now = util::now_rfc3339();
    store::create_run(pool, &run_id, Some(id), None, true, &body, &json!({}), &usage, &now).await.unwrap();
    runtime::execute_run(
        pool.clone(),
        RunParams { run_id: run_id.clone(), agent_id: Some(id.into()), agent_version: None, ephemeral: true, snapshot: body, input: json!({}) },
        Arc::new(RunControl::new()),
        None,
        RunDeps::new(Arc::new(ApprovalRegistry::new())),
    )
    .await;
    let d = store::get_run(pool, &run_id).await.unwrap();
    println!("  {name}: {}", d.status);
    if let Some(out) = &d.output {
        println!("    output: {}", serde_json::to_string(out).unwrap());
    }
    if let Some(err) = &d.error {
        println!("    error:  {}", err.get("message").and_then(Value::as_str).unwrap_or(""));
    }
}

#[tokio::test]
#[ignore = "mutates the live DB + hits codex; run with the app closed and APP_DB set"]
async fn use_real_models() {
    let src = std::env::var("APP_DB").expect("set APP_DB");
    let backup = format!("{src}.bak-{}", util::new_id("real"));
    std::fs::copy(&src, &backup).unwrap();
    println!("Backup: {backup}\n");
    let pool = db::init_pool(&std::path::PathBuf::from(&src)).await.unwrap();

    // Connect codex as the ACTIVE provider — this drives every agent (portable).
    provider_connections::connect(&pool, "codex-cli", "", "", None).await.expect("connect codex (is it on PATH + signed in?)");
    provider_connections::set_default(&pool, "codex-cli").await.unwrap();
    println!("Active provider: codex-cli (default)\n");

    // Point the shared profile at codex too (used if the provider is disconnected).
    let draft = registry::get(&pool, MODEL_PROFILE).await.unwrap();
    let mut b = draft.body.clone();
    let m = b.as_object_mut().unwrap();
    m.insert("provider".into(), json!("codex-cli"));
    m.insert("modelId".into(), json!("")); // blank → codex's default model
    m.insert("name".into(), json!("Codex (local CLI)"));
    registry::save_draft(&pool, MODEL_PROFILE, draft.revision, b).await.unwrap();
    registry::publish(&pool, MODEL_PROFILE).await.unwrap();

    println!("Running your agents on codex (input = {{}}):");
    for a in registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap().iter().filter(|a| a.status == "published") {
        run_agent(&pool, &a.id, &a.name).await;
    }
    println!("\n(News Fetcher is expected to fail: it grants a tool, which codex cannot call — the error is surfaced, not faked.)");
}
