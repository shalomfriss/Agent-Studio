//! Harness runtime tests (AC-04/05/06/07 + Milestone 3 approvals/evaluators).
//!
//! All deterministic — no credentials, no network.

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::runtime::approvals::{ApprovalDecision, ApprovalRegistry};
use agent_studio_lib::runtime::model::GrantedTool;
use agent_studio_lib::runtime::store::RunDetail;
use agent_studio_lib::runtime::tools::{authorize, Authorization, GateDenial};
use agent_studio_lib::runtime::{self, approvals, store, RunControl, RunDeps, RunParams};
use agent_studio_lib::{db, registry, seed, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::Duration;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("rttest")));
    db::init_pool(&path).await.unwrap()
}

fn deps() -> RunDeps {
    RunDeps::new(Arc::new(ApprovalRegistry::new()))
}

async fn run_to_completion(pool: &SqlitePool, snapshot: Value, input: Value, control: Arc<RunControl>) -> RunDetail {
    let run_id = util::new_id("run");
    let usage = runtime::initial_usage(&snapshot);
    let now = util::now_rfc3339();
    store::create_run(pool, &run_id, None, None, true, &snapshot, &input, &usage, &now).await.unwrap();
    runtime::execute_run(pool.clone(), RunParams {
        run_id: run_id.clone(),
        agent_id: None, agent_version: None, ephemeral: true, snapshot, input,
    }, control, None, deps()).await;
    store::get_run(pool, &run_id).await.unwrap()
}

fn event_kinds(events: &[store::RunEventDto]) -> Vec<String> {
    events.iter().map(|e| e.kind.clone()).collect()
}

// AC-05: read tool then valid JSON; ordered trace; budgets reflect usage.
#[tokio::test]
async fn full_run_reads_tool_then_valid_output() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    let agent = agents.iter().find(|a| a.has_draft).expect("the Document Analyst draft");
    let body = registry::get(&pool, &agent.id).await.unwrap().body;
    let detail = run_to_completion(&pool, body, json!({ "documentId": "doc_123" }), Arc::new(RunControl::new())).await;

    assert_eq!(detail.status, "succeeded");
    let findings = detail.output.as_ref().unwrap().pointer("/findings/0").unwrap().as_str().unwrap();
    assert!(findings.contains("revenue"), "expected tool evidence in output, got: {findings}");

    let events = store::list_run_events(&pool, &detail.id, 0).await.unwrap();
    let kinds = event_kinds(&events);
    assert_eq!(kinds.first().unwrap(), "run.started");
    let tr = kinds.iter().position(|k| k == "tool.requested").unwrap();
    let tc = kinds.iter().position(|k| k == "tool.completed").unwrap();
    let mc = kinds.iter().position(|k| k == "model.completed").unwrap();
    assert!(tr < tc && tc < mc);
    assert_eq!(kinds.last().unwrap(), "run.status");

    let u = detail.usage.unwrap();
    assert_eq!(u.pointer("/toolCalls").unwrap().as_u64().unwrap(), 1);
    assert!(u.pointer("/turns").unwrap().as_u64().unwrap() >= 2);
}

// Attached skills (always-activation) and knowledge sources are loaded into the
// run context and reported on the trace.
#[tokio::test]
async fn skills_and_knowledge_load_into_context() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    // The Document Analyst is the draft agent with an always-on skill + knowledge.
    let agents = registry::list(&pool, Some(ResourceKind::Agent), None, None).await.unwrap();
    let analyst = agents.iter().find(|a| a.has_draft).expect("draft analyst");
    let body = registry::get(&pool, &analyst.id).await.unwrap().body;

    let detail = run_to_completion(&pool, body, json!({ "documentId": "doc_123" }), Arc::new(RunControl::new())).await;
    assert_eq!(detail.status, "succeeded");

    let events = store::list_run_events(&pool, &detail.id, 0).await.unwrap();
    let ctx = events.iter().find(|e| e.kind == "context.assembled").expect("context.assembled event");
    let skills = ctx.payload.pointer("/skills").and_then(|v| v.as_array()).unwrap();
    assert!(skills.iter().any(|s| s.as_str() == Some("Information extraction")), "skill must be loaded");
    assert!(ctx.payload.pointer("/knowledgeChunks").unwrap().as_u64().unwrap() >= 1, "knowledge must be retrieved");
}

fn repair_snapshot(max_retries: u64) -> Value {
    json!({
        "name": "Repairable",
        "model": { "provider": "fake" },
        "instructions": "produce output",
        "inputSchema": { "type": "object", "properties": { "forceRepair": { "type": "boolean" } } },
        "outputSchema": { "type": "object", "required": ["result"], "properties": { "result": { "type": "string" } }, "additionalProperties": false },
        "tools": [], "evaluators": [],
        "execution": { "maxTurns": 8, "maxToolCalls": 12, "maxRetries": max_retries, "timeoutMs": 120000, "maxInputTokens": 16000, "maxOutputTokens": 2000 }
    })
}

// No model configured (no provider connected, no model on the agent) must fail
// with a clear error — never a silent fake substitution.
#[tokio::test]
async fn no_model_configured_errors_instead_of_faking() {
    let pool = fresh_pool().await;
    let snapshot = json!({
        "name": "No model",
        "instructions": "do",
        "inputSchema": { "type": "object", "additionalProperties": true },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "tools": [], "evaluators": [],
        "execution": { "maxTurns": 8, "maxToolCalls": 12, "maxRetries": 2, "timeoutMs": 120000, "maxInputTokens": 16000, "maxOutputTokens": 2000 }
    });
    let detail = run_to_completion(&pool, snapshot, json!({}), Arc::new(RunControl::new())).await;
    assert_eq!(detail.status, "failed");
    assert_eq!(detail.error.unwrap().pointer("/code").unwrap().as_str().unwrap(), "no_model");
}

#[tokio::test]
async fn invalid_output_repairs_within_budget() {
    let pool = fresh_pool().await;
    let detail = run_to_completion(&pool, repair_snapshot(2), json!({ "forceRepair": true }), Arc::new(RunControl::new())).await;
    assert_eq!(detail.status, "succeeded");
    let kinds = event_kinds(&store::list_run_events(&pool, &detail.id, 0).await.unwrap());
    assert!(kinds.iter().filter(|k| *k == "eval.completed").count() >= 2);
}

#[tokio::test]
async fn invalid_output_exhausts_to_typed_failure() {
    let pool = fresh_pool().await;
    let detail = run_to_completion(&pool, repair_snapshot(0), json!({ "forceRepair": true }), Arc::new(RunControl::new())).await;
    assert_eq!(detail.status, "failed");
    assert!(detail.output.is_none(), "invalid output must not be presented as success");
}

#[tokio::test]
async fn cancellation_yields_terminal_state() {
    let pool = fresh_pool().await;
    let control = Arc::new(RunControl::new());
    control.cancel();
    let detail = run_to_completion(&pool, repair_snapshot(2), json!({}), control).await;
    assert_eq!(detail.status, "canceled");
}

// Streaming emits model.delta events before the completion.
#[tokio::test]
async fn streaming_emits_deltas() {
    let pool = fresh_pool().await;
    let mut snap = repair_snapshot(2);
    snap["execution"]["streaming"] = json!(true);
    let detail = run_to_completion(&pool, snap, json!({}), Arc::new(RunControl::new())).await;
    assert_eq!(detail.status, "succeeded");
    let kinds = event_kinds(&store::list_run_events(&pool, &detail.id, 0).await.unwrap());
    assert!(kinds.iter().any(|k| k == "model.delta"), "expected streamed deltas");
}

// AC-04 at the gateway: refuse bad args / ungranted / require approval for writes.
#[test]
fn gateway_enforces_policy() {
    let read = GrantedTool {
        id: "read_x".into(), name: "read_x".into(), description: "".into(),
        input_schema: json!({ "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } }),
        operation: "read".into(), adapter_ref: "local.read_document".into(), approval: "never".into(), scopes: vec![],
        mcp_server: None,
    };
    let write = GrantedTool { operation: "write".into(), approval: "on_write".into(), ..read.clone() };
    let tools = vec![read.clone(), write.clone()];

    assert!(matches!(authorize(&tools, "read_x", &json!({ "id": "a" })), Ok(Authorization::Allowed(_))));
    assert!(matches!(authorize(&tools, "read_x", &json!({})), Err(GateDenial::InvalidArgs(_))));
    assert!(matches!(authorize(&tools, "nope", &json!({ "id": "a" })), Err(GateDenial::NotGranted)));
    assert!(matches!(authorize(&[write], "read_x", &json!({ "id": "a" })), Ok(Authorization::NeedsApproval(_))));
}

/// Publish a local write tool that requires approval, and build an agent
/// snapshot that grants it.
async fn write_tool_agent(pool: &SqlitePool) -> Value {
    let t = registry::create(pool, ResourceKind::Tool, "apply_change").await.unwrap();
    let mut body = t.body.clone();
    body["operation"] = json!("write");
    body["adapterRef"] = json!("local.write_noop");
    body["inputSchema"] = json!({ "type": "object", "properties": {}, "additionalProperties": true });
    registry::save_draft(pool, &t.id, t.revision, body).await.unwrap();
    let v = registry::publish(pool, &t.id).await.unwrap();

    json!({
        "name": "Writer",
        "model": { "provider": "fake" },
        "instructions": "apply the change",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": true },
        "outputSchema": { "type": "object", "properties": {}, "additionalProperties": true },
        "tools": [{ "id": t.id, "version": v.version, "approval": "on_write", "scopes": [] }],
        "evaluators": [],
        "execution": { "maxTurns": 8, "maxToolCalls": 12, "maxRetries": 2, "timeoutMs": 120000, "maxInputTokens": 16000, "maxOutputTokens": 2000 }
    })
}

async fn spawn_run(pool: &SqlitePool, snapshot: Value, registry_arc: Arc<ApprovalRegistry>) -> (String, tokio::task::JoinHandle<()>) {
    let run_id = util::new_id("run");
    let usage = runtime::initial_usage(&snapshot);
    let now = util::now_rfc3339();
    store::create_run(pool, &run_id, None, None, true, &snapshot, &json!({}), &usage, &now).await.unwrap();
    let pool2 = pool.clone();
    let rid = run_id.clone();
    let deps = RunDeps { approvals: registry_arc, secret_values: vec![] };
    let handle = tokio::spawn(async move {
        runtime::execute_run(pool2, RunParams {
            run_id: rid, agent_id: None, agent_version: None, ephemeral: true, snapshot, input: json!({}),
        }, Arc::new(RunControl::new()), None, deps).await;
    });
    (run_id, handle)
}

async fn wait_pending(pool: &SqlitePool, run_id: &str) -> String {
    for _ in 0..200 {
        let rows = approvals::list_for_run(pool, run_id).await.unwrap();
        if let Some(p) = rows.iter().find(|r| r.status == "pending") {
            return p.id.clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no pending approval appeared");
}

// AC-04 / Approvals: approving a protected write lets it execute.
#[tokio::test]
async fn approval_approve_resumes_and_runs() {
    let pool = fresh_pool().await;
    let snapshot = write_tool_agent(&pool).await;
    let reg = Arc::new(ApprovalRegistry::new());
    let (run_id, handle) = spawn_run(&pool, snapshot, reg.clone()).await;

    let approval_id = wait_pending(&pool, &run_id).await;
    assert!(reg.resolve(&approval_id, ApprovalDecision::Approve));
    handle.await.unwrap();

    let detail = store::get_run(&pool, &run_id).await.unwrap();
    assert_eq!(detail.status, "succeeded");
    let rows = approvals::list_for_run(&pool, &run_id).await.unwrap();
    assert_eq!(rows[0].status, "approved");
}

// Approvals: denying a protected write never executes it (terminal failure).
#[tokio::test]
async fn approval_deny_blocks_execution() {
    let pool = fresh_pool().await;
    let snapshot = write_tool_agent(&pool).await;
    let reg = Arc::new(ApprovalRegistry::new());
    let (run_id, handle) = spawn_run(&pool, snapshot, reg.clone()).await;

    let approval_id = wait_pending(&pool, &run_id).await;
    assert!(reg.resolve(&approval_id, ApprovalDecision::Deny { reason: Some("nope".into()) }));
    handle.await.unwrap();

    let detail = store::get_run(&pool, &run_id).await.unwrap();
    assert_eq!(detail.status, "failed");
    assert_eq!(detail.error.unwrap().pointer("/code").unwrap().as_str().unwrap(), "approval_denied");
}

// Evaluators: a blocking rule evaluator failure gates success and drives repair,
// an advisory one only reports.
fn evaluated_snapshot(evaluator_id: &str, evaluator_version: &str, blocking: bool) -> Value {
    json!({
        "name": "Evaluated",
        "model": { "provider": "fake" },
        "instructions": "produce",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": true },
        "outputSchema": { "type": "object", "required": ["result"], "properties": { "result": { "type": "string" } }, "additionalProperties": true },
        "tools": [],
        "evaluators": [{ "id": evaluator_id, "version": evaluator_version, "blocking": blocking }],
        "execution": { "maxTurns": 8, "maxToolCalls": 12, "maxRetries": 2, "timeoutMs": 120000, "maxInputTokens": 16000, "maxOutputTokens": 2000 }
    })
}

async fn publish_rule_evaluator(pool: &SqlitePool, check: Value) -> (String, String) {
    let e = registry::create(pool, ResourceKind::Evaluator, "rule-eval").await.unwrap();
    let mut body = e.body.clone();
    body["type"] = json!("rule");
    body["config"] = json!({ "checks": [check] });
    registry::save_draft(pool, &e.id, e.revision, body).await.unwrap();
    let v = registry::publish(pool, &e.id).await.unwrap();
    (e.id, v.version)
}

#[tokio::test]
async fn advisory_evaluator_reports_without_blocking() {
    let pool = fresh_pool().await;
    // A check that always fails (requires a key the output lacks).
    let (id, ver) = publish_rule_evaluator(&pool, json!({ "kind": "requiredKeys", "keys": ["missing"] })).await;
    let detail = run_to_completion(&pool, evaluated_snapshot(&id, &ver, false), json!({}), Arc::new(RunControl::new())).await;
    // Advisory failure does not block: the run still succeeds.
    assert_eq!(detail.status, "succeeded");
    let kinds = event_kinds(&store::list_run_events(&pool, &detail.id, 0).await.unwrap());
    assert!(kinds.iter().filter(|k| *k == "eval.completed").count() >= 2);
}

#[tokio::test]
async fn blocking_evaluator_fails_the_run() {
    let pool = fresh_pool().await;
    let (id, ver) = publish_rule_evaluator(&pool, json!({ "kind": "requiredKeys", "keys": ["missing"] })).await;
    let detail = run_to_completion(&pool, evaluated_snapshot(&id, &ver, true), json!({}), Arc::new(RunControl::new())).await;
    assert_eq!(detail.status, "failed");
    assert_eq!(detail.error.unwrap().pointer("/code").unwrap().as_str().unwrap(), "evaluation_failed");
}

// Redaction masks secret values and sensitive keys in persisted trace payloads.
#[tokio::test]
async fn redaction_masks_sensitive_values() {
    use agent_studio_lib::runtime::redact::redact;
    let v = json!({ "apiKey": "sk-123", "nested": { "password": "hunter2" }, "note": "topsecret" });
    let out = redact(&v, &["topsecret".to_string()]);
    assert_eq!(out.pointer("/apiKey").unwrap().as_str().unwrap(), "«redacted»");
    assert_eq!(out.pointer("/nested/password").unwrap().as_str().unwrap(), "«redacted»");
    assert_eq!(out.pointer("/note").unwrap().as_str().unwrap(), "«redacted»");
}
