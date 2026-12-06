//! Repair the user's workflows: re-pin the published one to the fixed agent
//! version, and make the empty draft a valid pass-through. Then run them.
//! Run with the app closed:
//!   APP_DB=... cargo test --test fix_my_workflows -- --ignored --nocapture --test-threads=1

use agent_studio_lib::runtime::approvals::ApprovalRegistry;
use agent_studio_lib::runtime::events::EventEmitter;
use agent_studio_lib::workflow::engine::{execute_workflow, WorkflowParams};
use agent_studio_lib::runtime::{store, RunControl};
use agent_studio_lib::{db, registry, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;

const WF_DRAFT: &str = "workflow_869bb50ecfe4";
const WF_PUBLISHED: &str = "workflow_f76af3939dee";

fn obj(b: &mut Value) -> &mut serde_json::Map<String, Value> {
    b.as_object_mut().unwrap()
}

async fn edit_and_publish(pool: &SqlitePool, id: &str, mutate: impl FnOnce(&mut Value)) {
    let draft = registry::get(pool, id).await.unwrap();
    let mut body = draft.body.clone();
    mutate(&mut body);
    registry::save_draft(pool, id, draft.revision, body).await.unwrap();
    let pr = registry::publish(pool, id).await.unwrap();
    println!("  published {id} → v{}", pr.version);
}

async fn run_workflow(pool: &SqlitePool, id: &str, name: &str) {
    let body = registry::get(pool, id).await.unwrap().body;
    let run_id = util::new_id("wf");
    let usage = agent_studio_lib::runtime::initial_usage(&json!({}));
    let now = util::now_rfc3339();
    store::create_run(pool, &run_id, Some(id), None, true, &body, &json!({ "text": "test" }), &usage, &now).await.unwrap();
    store::mark_run_lineage(pool, &run_id, "workflow", None, None).await.unwrap();
    let noop: Option<Arc<dyn EventEmitter>> = None;
    execute_workflow(
        pool.clone(),
        WorkflowParams { run_id: run_id.clone(), workflow_id: Some(id.into()), workflow_version: None, snapshot: body, input: json!({ "text": "test" }) },
        Arc::new(RunControl::new()),
        noop,
        Arc::new(ApprovalRegistry::new()),
        vec![],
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
async fn fix_my_workflows() {
    let src = std::env::var("APP_DB").expect("set APP_DB");
    let backup = format!("{src}.bak-{}", util::new_id("wffix"));
    std::fs::copy(&src, &backup).unwrap();
    println!("Backup: {backup}\n");
    let pool = db::init_pool(&std::path::PathBuf::from(&src)).await.unwrap();

    // Published workflow: re-pin the agent node to the latest (fixed) agent.
    println!("Fixing published workflow ({WF_PUBLISHED}):");
    edit_and_publish(&pool, WF_PUBLISHED, |b| {
        if let Some(nodes) = b.get_mut("nodes").and_then(|v| v.as_array_mut()) {
            for n in nodes {
                if n.get("type").and_then(|v| v.as_str()) == Some("agent") {
                    if let Some(a) = n.get_mut("agent").and_then(|a| a.as_object_mut()) {
                        a.insert("version".into(), Value::Null); // re-pin latest on publish
                    }
                }
            }
        }
        obj(b).insert("inputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
        obj(b).insert("outputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
    })
    .await;

    // Draft workflow: connect input → output so it's a valid, runnable graph.
    println!("Fixing draft workflow ({WF_DRAFT}):");
    edit_and_publish(&pool, WF_DRAFT, |b| {
        obj(b).insert("inputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
        obj(b).insert("outputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
        obj(b).insert("edges".into(), json!([
            { "id": "e1", "from": { "nodeId": "input" }, "to": { "nodeId": "output" } }
        ]));
    })
    .await;

    println!("\nVerifying workflow runs:");
    run_workflow(&pool, WF_PUBLISHED, "Published workflow").await;
    run_workflow(&pool, WF_DRAFT, "Draft workflow").await;
}
