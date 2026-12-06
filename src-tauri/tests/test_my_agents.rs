//! Run the user's actual agents (from the live app DB) through the real run
//! loop — against a COPY, so the live database is never touched. Ignored by
//! default; run with the app closed:
//!   APP_DB="$HOME/Library/Application Support/dev.agentstudio.app/agent-studio.db" \
//!     cargo test --test test_my_agents -- --ignored --nocapture --test-threads=1

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::runtime::approvals::ApprovalRegistry;
use agent_studio_lib::runtime::{self, store, RunControl, RunDeps, RunParams};
use agent_studio_lib::{db, registry, util};
use serde_json::{json, Value};
use std::sync::Arc;

#[tokio::test]
#[ignore = "runs the user's real agents (may hit codex); set APP_DB and run with --ignored"]
async fn run_my_agents() {
    let src = std::env::var("APP_DB").expect("set APP_DB to the app's agent-studio.db path");

    // Copy the DB (+ WAL/SHM sidecars) to a throwaway location so we never
    // write to the live database.
    let tmp = std::env::temp_dir().join(format!("{}.db", util::new_id("myagents")));
    std::fs::copy(&src, &tmp).expect("copy db");
    for ext in ["-wal", "-shm"] {
        let s = format!("{src}{ext}");
        if std::path::Path::new(&s).exists() {
            let _ = std::fs::copy(&s, format!("{}{ext}", tmp.to_string_lossy()));
        }
    }
    let pool = db::init_pool(&tmp).await.expect("open copied db");

    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    println!("\nFound {} agent(s):", agents.len());
    for a in &agents {
        println!("  - {} [{}]{}", a.name, a.status, if a.broken { " (BROKEN)" } else { "" });
    }

    for a in agents.iter().filter(|a| a.status == "published") {
        println!("\n=== Running '{}' with input {{}} ===", a.name);
        let body = registry::get(&pool, &a.id).await.unwrap().body;

        let run_id = util::new_id("run");
        let usage = runtime::initial_usage(&body);
        let now = util::now_rfc3339();
        store::create_run(&pool, &run_id, Some(&a.id), None, true, &body, &json!({}), &usage, &now).await.unwrap();
        let deps = RunDeps::new(Arc::new(ApprovalRegistry::new()));
        runtime::execute_run(
            pool.clone(),
            RunParams { run_id: run_id.clone(), agent_id: Some(a.id.clone()), agent_version: None, ephemeral: true, snapshot: body, input: json!({}) },
            Arc::new(RunControl::new()),
            None,
            deps,
        )
        .await;

        let detail = store::get_run(&pool, &run_id).await.unwrap();
        println!("  status: {}", detail.status);
        if let Some(out) = &detail.output {
            println!("  output: {}", serde_json::to_string(out).unwrap_or_default());
        }
        if let Some(err) = &detail.error {
            println!("  error:  {}", err.get("message").and_then(Value::as_str).unwrap_or(""));
        }
    }
}
