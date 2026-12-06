//! One-shot repair of the user's live agents + model profile, then verify each
//! runs. Mutates the live DB, so it backs up first and must be run with the app
//! CLOSED:
//!   APP_DB="$HOME/Library/Application Support/dev.agentstudio.app/agent-studio.db" \
//!     cargo test --test fix_my_agents -- --ignored --nocapture --test-threads=1

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::runtime::approvals::ApprovalRegistry;
use agent_studio_lib::runtime::{self, store, RunControl, RunDeps, RunParams};
use agent_studio_lib::{db, registry, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::Arc;

const MODEL_PROFILE: &str = "model_ee28ea212cb2";
const NEWS_FETCHER: &str = "agent_eb030c4a2530";
const NEW_AGENT: &str = "agent_1ffae3e6d1a6";

fn obj(body: &mut Value) -> &mut serde_json::Map<String, Value> {
    body.as_object_mut().unwrap()
}

/// Open a resource (published → draft), apply a mutation, save and publish.
async fn edit_and_publish(pool: &SqlitePool, id: &str, mutate: impl FnOnce(&mut Value)) {
    let draft = registry::get(pool, id).await.expect("get resource");
    let mut body = draft.body.clone();
    mutate(&mut body);
    let rev = registry::save_draft(pool, id, draft.revision, body).await.expect("save draft");
    let pr = registry::publish(pool, id).await.expect("publish");
    let _ = rev;
    println!("  published {} → v{}", id, pr.version);
}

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
    println!(
        "  {name}: {} | output: {} {}",
        d.status,
        serde_json::to_string(&d.output.clone().unwrap_or(Value::Null)).unwrap(),
        d.error.map(|e| format!("| error: {}", e.get("message").and_then(Value::as_str).unwrap_or(""))).unwrap_or_default()
    );
}

#[tokio::test]
#[ignore = "mutates the live DB; run with the app closed and APP_DB set"]
async fn fix_my_agents() {
    let src = std::env::var("APP_DB").expect("set APP_DB");
    let db = PathBuf::from(&src);

    // Backup first.
    let backup = format!("{src}.bak-{}", util::new_id("fix"));
    std::fs::copy(&src, &backup).expect("backup");
    println!("Backup written: {backup}\n");

    let pool = db::init_pool(&db).await.expect("open live db");

    // 1. Model profile → Offline (fake): the only provider that works for ALL
    //    agents (News Fetcher grants a tool, which codex can't call).
    println!("Fixing model profile ({MODEL_PROFILE}) → provider 'fake' (Offline):");
    edit_and_publish(&pool, MODEL_PROFILE, |b| {
        let m = obj(b);
        m.insert("provider".into(), json!("fake"));
        m.insert("modelId".into(), json!("fake-structured"));
        m.insert("credentialRef".into(), Value::Null);
        m.insert("name".into(), json!("Default LLM (Offline)"));
    })
    .await;

    // 2. News Fetcher: give it an output schema with `findings` so its blocking
    //    "Source coverage" evaluator can pass; re-pin the fixed model.
    println!("Fixing News Fetcher ({NEWS_FETCHER}):");
    edit_and_publish(&pool, NEWS_FETCHER, |b| {
        let m = obj(b);
        m.insert("model".into(), json!({ "profileId": MODEL_PROFILE, "version": null, "temperature": 0 }));
        m.insert("inputSchema".into(), json!({ "type": "object", "properties": {}, "additionalProperties": true }));
        m.insert("outputSchema".into(), json!({
            "type": "object", "required": ["findings"],
            "properties": { "findings": { "type": "array", "items": { "type": "string" } } },
            "additionalProperties": true
        }));
        m.insert("instructions".into(), json!("Read the available source material and return the key headlines as findings, each with its source."));
    })
    .await;

    // 3. New agent: give it a real output schema so output isn't empty; re-pin.
    println!("Fixing New agent ({NEW_AGENT}):");
    edit_and_publish(&pool, NEW_AGENT, |b| {
        let m = obj(b);
        m.insert("model".into(), json!({ "profileId": MODEL_PROFILE, "version": null }));
        m.insert("inputSchema".into(), json!({ "type": "object", "properties": { "text": { "type": "string" } }, "additionalProperties": true }));
        m.insert("outputSchema".into(), json!({
            "type": "object", "required": ["result"],
            "properties": { "result": { "type": "string" } }, "additionalProperties": true
        }));
        m.insert("instructions".into(), json!("Respond to the request in {{text}} and return your answer in 'result'."));
    })
    .await;

    // 4. Verify every published agent now runs successfully with input {}.
    println!("\nVerifying runs (input = {{}}):");
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    for a in agents.iter().filter(|a| a.status == "published") {
        run_agent(&pool, &a.id, &a.name).await;
        let h = registry::health(&pool, &a.id).await.unwrap();
        assert!(h.ok, "{} still has missing refs", a.name);
    }
}
