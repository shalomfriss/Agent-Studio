//! Live demonstration: run a workflow whose agents use the local **codex** CLI.
//!
//! This is credential-gated and hits the real `codex` binary, so it is ignored
//! by default. Run explicitly (requires codex installed + signed in):
//!   cargo test --test demo_codex -- --ignored --nocapture --test-threads=1

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::runtime::approvals::ApprovalRegistry;
use agent_studio_lib::runtime::store::{self, RunDetail};
use agent_studio_lib::runtime::RunControl;
use agent_studio_lib::workflow::engine::{execute_workflow, WorkflowParams};
use agent_studio_lib::{db, provider_connections, registry, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("codexdemo")));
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
    (run_id.clone(), store::get_run(pool, &run_id).await.unwrap())
}

async fn print_trace(pool: &SqlitePool, run_id: &str) {
    for e in store::list_run_events(pool, run_id, 0).await.unwrap() {
        let p = &e.payload;
        match e.kind.as_str() {
            "node.started" => {
                println!("  ▸ started: {}", p.get("nodeId").and_then(|v| v.as_str()).unwrap_or(""));
                if let Some(child) = p.get("childRunId").and_then(|v| v.as_str()) {
                    for c in store::list_run_events(pool, child, 0).await.unwrap() {
                        if c.kind == "model.completed" {
                            println!("      · model ✦ {}", c.payload.get("text").and_then(|v| v.as_str()).unwrap_or(""));
                        }
                    }
                }
            }
            "node.completed" => println!("  ✓ completed: {} → {}", p.get("nodeId").and_then(|v| v.as_str()).unwrap_or(""), serde_json::to_string(p.get("output").unwrap_or(&Value::Null)).unwrap()),
            "node.failed" => println!("  ✗ failed: {} — {}", p.get("nodeId").and_then(|v| v.as_str()).unwrap_or(""), p.pointer("/error/message").and_then(|v| v.as_str()).unwrap_or("")),
            "workflow.status" => println!("  ◼ workflow {}", p.get("status").and_then(|v| v.as_str()).unwrap_or("")),
            _ => {}
        }
    }
}

#[tokio::test]
#[ignore = "hits the real codex CLI; run with --ignored"]
async fn run_two_agent_chain_on_codex() {
    let pool = fresh_pool().await;

    // Connect the local codex CLI (no API key) and make it the default provider.
    provider_connections::connect(&pool, "codex-cli", "", "", None).await.expect("connect codex-cli (is `codex` on PATH + signed in?)");
    provider_connections::set_default(&pool, "codex-cli").await.unwrap();
    let codex_profile = provider_connections::list(&pool)
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.provider == "codex-cli")
        .and_then(|p| p.model_profile_id)
        .expect("codex model profile");
    let codex_ver = registry::get(&pool, &codex_profile).await.unwrap().latest_version.unwrap();
    println!("Connected provider: codex-cli (default), profile {codex_profile} v{codex_ver}\n");

    // Two tool-free agents chained: Extractor → Summarizer, both on the codex profile.
    async fn publish_agent(pool: &SqlitePool, name: &str, instructions: &str, profile: &str, pver: &str) -> (String, String) {
        let a = registry::create(pool, ResourceKind::Agent, name).await.unwrap();
        let mut b = a.body.clone();
        let o = b.as_object_mut().unwrap();
        o.insert("objective".into(), json!(instructions));
        o.insert("instructions".into(), json!(instructions));
        o.insert("model".into(), json!({ "profileId": profile, "version": pver }));
        o.insert("inputSchema".into(), json!({ "type": "object", "properties": { "text": { "type": "string" } }, "additionalProperties": true }));
        o.insert("outputSchema".into(), json!({ "type": "object", "required": ["text"], "properties": { "text": { "type": "string" } }, "additionalProperties": true }));
        registry::save_draft(pool, &a.id, a.revision, b).await.unwrap();
        let v = registry::publish(pool, &a.id).await.unwrap();
        (a.id, v.version)
    }
    let (extract, ev) = publish_agent(&pool, "Extractor", "Extract the single most important fact from the input text and return it as {\"text\": <fact>}.", &codex_profile, &codex_ver).await;
    let (summ, sv) = publish_agent(&pool, "Summarizer", "Rewrite the input text as a one-sentence summary and return {\"text\": <summary>}.", &codex_profile, &codex_ver).await;

    let wf = registry::create(&pool, ResourceKind::Workflow, "Codex chain").await.unwrap();
    let mut wb = wf.body.clone();
    let o = wb.as_object_mut().unwrap();
    o.insert("inputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
    o.insert("outputSchema".into(), json!({ "type": "object", "additionalProperties": true }));
    o.insert("nodes".into(), json!([
        { "id": "extract", "type": "agent", "label": "Extract", "agent": { "id": extract, "version": ev }, "start": true },
        { "id": "summarize", "type": "agent", "label": "Summarize", "agent": { "id": summ, "version": sv }, "finish": true }
    ]));
    o.insert("edges".into(), json!([
        { "id": "e1", "from": { "nodeId": "extract", "path": "/text" }, "to": { "nodeId": "summarize", "port": "text" } }
    ]));
    registry::save_draft(&pool, &wf.id, wf.revision, wb).await.unwrap();

    println!("=== Running workflow 'Codex chain' (Extract → Summarize) on codex ===");
    let input = json!({ "text": "Our Q3 revenue grew 12% year over year, driven by enterprise renewals, while headcount stayed flat." });
    println!("Input: {}\n", serde_json::to_string(&input).unwrap());

    let (run_id, detail) = run(&pool, &wf.id, input).await;
    print_trace(&pool, &run_id).await;
    println!("\nStatus: {}", detail.status);
    println!("Final output: {}", serde_json::to_string_pretty(&detail.output.clone().unwrap_or(Value::Null)).unwrap());
    if let Some(err) = &detail.error {
        println!("Error: {}", serde_json::to_string_pretty(err).unwrap());
    }

    assert_eq!(detail.status, "succeeded", "codex workflow did not succeed");
    assert_eq!(store::list_child_runs(&pool, &run_id).await.unwrap().len(), 2);
}
