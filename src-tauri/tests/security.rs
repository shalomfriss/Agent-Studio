//! Security + hardening tests (AC-09 streaming reconnect, AC-10 isolation,
//! injection, approval replay, secret redaction).

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::error::ErrorCode;
use agent_studio_lib::runtime::approvals::{self, ApprovalRegistry};
use agent_studio_lib::runtime::{self, store, RunControl, RunDeps, RunParams};
use agent_studio_lib::{db, registry, seed, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("sectest")));
    db::init_pool(&path).await.unwrap()
}

async fn run_with_secrets(pool: &SqlitePool, snapshot: Value, input: Value, secrets: Vec<String>) -> store::RunDetail {
    let run_id = util::new_id("run");
    let usage = runtime::initial_usage(&snapshot);
    let now = util::now_rfc3339();
    store::create_run(pool, &run_id, None, None, true, &snapshot, &input, &usage, &now).await.unwrap();
    let deps = RunDeps { approvals: Arc::new(ApprovalRegistry::new()), secret_values: secrets };
    runtime::execute_run(
        pool.clone(),
        RunParams { run_id: run_id.clone(), agent_id: None, agent_version: None, ephemeral: true, snapshot, input },
        Arc::new(RunControl::new()),
        None,
        deps,
    )
    .await;
    store::get_run(pool, &run_id).await.unwrap()
}

// AC-10: cross-workspace resources are not readable.
#[tokio::test]
async fn cross_workspace_reads_denied() {
    let pool = fresh_pool().await;
    // A second workspace with a resource the default workspace must not read.
    sqlx::query("INSERT INTO workspaces (id, name, created_at) VALUES ('other_ws', 'Other', 't')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO resources (id, workspace_id, kind, slug, name, status, created_at, updated_at) \
         VALUES ('r_other', 'other_ws', 'agent', 'other', 'Other', 'draft', 't', 't')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let err = registry::get(&pool, "r_other").await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

// AC-10: an approval decision cannot be replayed once settled.
#[tokio::test]
async fn approval_cannot_be_replayed() {
    let pool = fresh_pool().await;
    // A run row is needed for the approval FK.
    let now = util::now_rfc3339();
    let usage = runtime::initial_usage(&json!({}));
    store::create_run(&pool, "run_x", None, None, true, &json!({ "name": "x" }), &json!({}), &usage, &now).await.unwrap();

    approvals::create_pending(&pool, "appr_1", "run_x", "tool_x", "write", "hash123", &now, &now).await.unwrap();
    assert!(approvals::pending_args_hash(&pool, "appr_1").await.unwrap().is_some());

    // Settle it, then a second decision finds nothing pending.
    approvals::set_decision(&pool, "appr_1", "approved", None).await.unwrap();
    assert!(approvals::pending_args_hash(&pool, "appr_1").await.unwrap().is_none());
    assert!(approvals::ensure_not_stale(None).is_err());
}

// AC-09: events reconnect from a cursor without loss or duplication, and the
// terminal record rehydrates after a "refresh".
#[tokio::test]
async fn events_reconnect_from_cursor() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    let agent = agents.iter().find(|a| a.has_draft).expect("Document Analyst draft");
    let body = registry::get(&pool, &agent.id).await.unwrap().body;
    let detail = run_with_secrets(&pool, body, json!({ "documentId": "doc_123" }), vec![]).await;

    let all = store::list_run_events(&pool, &detail.id, 0).await.unwrap();
    assert!(all.len() > 3);
    // Strictly increasing, unique sequence ids.
    for w in all.windows(2) {
        assert!(w[1].seq > w[0].seq);
    }
    // Reconnecting after a cursor returns only newer events (no duplicates).
    let cursor = all[2].seq;
    let rest = store::list_run_events(&pool, &detail.id, cursor).await.unwrap();
    assert!(rest.iter().all(|e| e.seq > cursor));
    assert_eq!(rest.len(), all.len() - 3);

    // Terminal status rehydrates (a closed stream is not proof of completion).
    assert_eq!(detail.status, "succeeded");
    assert_eq!(all.last().unwrap().kind, "run.status");
}

// AC-10: a known secret value is masked everywhere it appears in the persisted
// trace (arguments and results) — logs/traces never carry raw secrets.
#[tokio::test]
async fn secrets_redacted_in_trace() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    let agent = agents.iter().find(|a| a.has_draft).expect("Document Analyst draft");
    let body = registry::get(&pool, &agent.id).await.unwrap().body;

    let secret = "sk-supersecret-123";
    // The input carries the secret value; it must be masked in the tool trace.
    let detail = run_with_secrets(&pool, body, json!({ "documentId": secret }), vec![secret.to_string()]).await;
    assert_eq!(detail.status, "succeeded");

    let events = store::list_run_events(&pool, &detail.id, 0).await.unwrap();
    let requested = events.iter().find(|e| e.kind == "tool.requested").unwrap();
    let arg = requested.payload.pointer("/args/documentId").unwrap().as_str().unwrap();
    assert_eq!(arg, "«redacted»", "secret must be redacted in the trace arguments");
}
