//! Demonstration: run workflows exactly as the playground does and print the
//! full trace (node events + each agent's child-run LLM output). Run with:
//!   cargo test --test demo_run -- --nocapture

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::runtime::approvals::ApprovalRegistry;
use agent_studio_lib::runtime::store::{self, RunDetail};
use agent_studio_lib::runtime::RunControl;
use agent_studio_lib::workflow::engine::{execute_workflow, WorkflowParams};
use agent_studio_lib::{db, registry, seed, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("demo")));
    db::init_pool(&path).await.unwrap()
}

async fn run(pool: &SqlitePool, wf_id: &str, input: Value) -> (String, RunDetail) {
    let body = registry::get(pool, wf_id).await.unwrap().body;
    let run_id = util::new_id("wf");
    let usage = agent_studio_lib::runtime::initial_usage(&json!({}));
    let now = util::now_rfc3339();
    store::create_run(pool, &run_id, Some(wf_id), None, true, &body, &input, &usage, &now).await.unwrap();
    store::mark_run_lineage(pool, &run_id, "workflow", None, None).await.unwrap();
    execute_workflow(
        pool.clone(),
        WorkflowParams { run_id: run_id.clone(), workflow_id: Some(wf_id.to_string()), workflow_version: None, snapshot: body, input },
        Arc::new(RunControl::new()),
        None,
        Arc::new(ApprovalRegistry::new()),
        vec![],
    )
    .await;
    let detail = store::get_run(pool, &run_id).await.unwrap();
    (run_id, detail)
}

/// Print the workflow trace and, for each agent node, its child run's events —
/// the same thing the playground now shows inline.
async fn print_trace(pool: &SqlitePool, run_id: &str) {
    let events = store::list_run_events(pool, run_id, 0).await.unwrap();
    for e in &events {
        let p = &e.payload;
        match e.kind.as_str() {
            "node.started" => {
                println!("  ▸ node started: {}", p.get("nodeId").and_then(|v| v.as_str()).unwrap_or(""));
                if let Some(child) = p.get("childRunId").and_then(|v| v.as_str()) {
                    let ce = store::list_run_events(pool, child, 0).await.unwrap();
                    for c in &ce {
                        let cp = &c.payload;
                        match c.kind.as_str() {
                            "context.assembled" => println!("      · context: {} skill(s), {} knowledge chunk(s)", cp.pointer("/skills").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0), cp.get("knowledgeChunks").and_then(|v| v.as_u64()).unwrap_or(0)),
                            "model.completed" => println!("      · model ✦ {}", cp.get("text").and_then(|v| v.as_str()).unwrap_or("")),
                            "tool.completed" => println!("      · tool ✓ {}", cp.get("toolId").and_then(|v| v.as_str()).unwrap_or("")),
                            "eval.completed" => println!("      · eval {} {}", if cp.get("pass").and_then(|v| v.as_bool()).unwrap_or(false) { "✓" } else { "✗" }, cp.get("evaluator").and_then(|v| v.as_str()).unwrap_or("")),
                            _ => {}
                        }
                    }
                }
            }
            "node.completed" => println!("  ✓ node completed: {}", p.get("nodeId").and_then(|v| v.as_str()).unwrap_or("")),
            "node.failed" => println!("  ✗ node failed: {} — {}", p.get("nodeId").and_then(|v| v.as_str()).unwrap_or(""), p.pointer("/error/message").and_then(|v| v.as_str()).unwrap_or("")),
            "workflow.status" => println!("  ◼ workflow {}", p.get("status").and_then(|v| v.as_str()).unwrap_or("")),
            _ => {}
        }
    }
}

#[tokio::test]
async fn run_seeded_research_pipeline() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let wf = &registry::list(&pool, Some(ResourceKind::Workflow), None, None).await.unwrap()[0];

    println!("\n=== Running seeded workflow: {} ===", wf.name);
    // Exactly what the playground sends (text + files + urls).
    let input = json!({ "text": "Our Q3 revenue grew 12% year over year.", "files": [], "urls": ["https://example.com/q3"] });
    println!("Input: {}", serde_json::to_string(&input).unwrap());
    let (run_id, detail) = run(&pool, &wf.id, input).await;

    print_trace(&pool, &run_id).await;
    println!("Status: {}", detail.status);
    println!("Output: {}\n", serde_json::to_string_pretty(&detail.output.clone().unwrap_or(Value::Null)).unwrap());
    assert_eq!(detail.status, "succeeded", "error: {:?}", detail.error);
}

#[tokio::test]
async fn run_two_agent_chain() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let model = {
        let m = &registry::list(&pool, Some(ResourceKind::Model), None, None).await.unwrap()[0];
        (m.id.clone(), m.latest_version.clone().unwrap())
    };

    // Build a 2-agent chain: Extractor → Summarizer, start→finish.
    async fn publish_agent(pool: &SqlitePool, name: &str, model: &(String, String)) -> (String, String) {
        let a = registry::create(pool, ResourceKind::Agent, name).await.unwrap();
        let mut b = a.body.clone();
        b.as_object_mut().unwrap().insert("objective".into(), json!("process the input text"));
        b.as_object_mut().unwrap().insert("instructions".into(), json!("process {{text}}"));
        b.as_object_mut().unwrap().insert("model".into(), json!({ "profileId": model.0, "version": model.1 }));
        b.as_object_mut().unwrap().insert("inputSchema".into(), json!({ "type": "object", "properties": { "text": { "type": "string" } }, "additionalProperties": true }));
        b.as_object_mut().unwrap().insert("outputSchema".into(), json!({ "type": "object", "required": ["text"], "properties": { "text": { "type": "string" } }, "additionalProperties": true }));
        registry::save_draft(pool, &a.id, a.revision, b).await.unwrap();
        let v = registry::publish(pool, &a.id).await.unwrap();
        (a.id, v.version)
    }
    let (extractor, ev) = publish_agent(&pool, "Extractor", &model).await;
    let (summarizer, sv) = publish_agent(&pool, "Summarizer2", &model).await;

    let wf = registry::create(&pool, ResourceKind::Workflow, "Extract then summarize").await.unwrap();
    let mut wb = wf.body.clone();
    wb.as_object_mut().unwrap().insert("inputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
    wb.as_object_mut().unwrap().insert("outputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
    wb.as_object_mut().unwrap().insert("nodes".into(), json!([
        { "id": "extract", "type": "agent", "label": "Extract", "agent": { "id": extractor, "version": ev }, "start": true },
        { "id": "summarize", "type": "agent", "label": "Summarize", "agent": { "id": summarizer, "version": sv }, "finish": true }
    ]));
    wb.as_object_mut().unwrap().insert("edges".into(), json!([
        { "id": "e1", "from": { "nodeId": "extract", "path": "/text" }, "to": { "nodeId": "summarize", "port": "text" } }
    ]));
    registry::save_draft(&pool, &wf.id, wf.revision, wb).await.unwrap();

    println!("\n=== Running 2-agent chain: Extract → Summarize ===");
    let (run_id, detail) = run(&pool, &wf.id, json!({ "text": "raw source document text" })).await;
    print_trace(&pool, &run_id).await;
    println!("Status: {}", detail.status);
    println!("Output: {}\n", serde_json::to_string_pretty(&detail.output.clone().unwrap_or(Value::Null)).unwrap());

    assert_eq!(detail.status, "succeeded", "error: {:?}", detail.error);
    // Two child agent runs were produced (one per agent node).
    assert_eq!(store::list_child_runs(&pool, &run_id).await.unwrap().len(), 2);
}
