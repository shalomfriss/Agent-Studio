//! Workflow engine tests (AC-08): typed mapping, cycle + type-mismatch
//! rejection, true/false branch activation, and join over a skipped branch.

use agent_studio_lib::contracts::ResourceKind;
use agent_studio_lib::runtime::approvals::ApprovalRegistry;
use agent_studio_lib::runtime::store::{self, RunDetail};
use agent_studio_lib::runtime::{self, RunControl};
use agent_studio_lib::workflow::compile::compile;
use agent_studio_lib::workflow::engine::{execute_workflow, WorkflowParams};
use agent_studio_lib::workflow::schema_check;
use agent_studio_lib::{db, registry, seed, util};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::sync::Arc;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("wftest")));
    db::init_pool(&path).await.unwrap()
}

async fn run_workflow(pool: &SqlitePool, body: Value, input: Value) -> RunDetail {
    let run_id = util::new_id("wf");
    let usage = runtime::initial_usage(&json!({}));
    let now = util::now_rfc3339();
    store::create_run(pool, &run_id, None, None, true, &body, &input, &usage, &now).await.unwrap();
    store::mark_run_lineage(pool, &run_id, "workflow", None, None).await.unwrap();
    execute_workflow(
        pool.clone(),
        WorkflowParams { run_id: run_id.clone(), workflow_id: None, workflow_version: None, snapshot: body, input },
        Arc::new(RunControl::new()),
        None,
        Arc::new(ApprovalRegistry::new()),
        vec![],
    )
    .await;
    store::get_run(pool, &run_id).await.unwrap()
}

async fn seeded_model(pool: &SqlitePool) -> (String, String) {
    seed::seed_if_empty(pool).await.unwrap();
    let m = &registry::list(pool, Some(ResourceKind::Model), None, None).await.unwrap()[0];
    (m.id.clone(), m.latest_version.clone().unwrap())
}

async fn publish_agent(pool: &SqlitePool, name: &str, in_schema: Value, out_schema: Value, model: &(String, String)) -> (String, String) {
    let a = registry::create(pool, ResourceKind::Agent, name).await.unwrap();
    let mut body = a.body.clone();
    body["objective"] = json!("do");
    body["instructions"] = json!("do it");
    body["model"] = json!({ "profileId": model.0, "version": model.1 });
    body["inputSchema"] = in_schema;
    body["outputSchema"] = out_schema;
    registry::save_draft(pool, &a.id, a.revision, body).await.unwrap();
    let v = registry::publish(pool, &a.id).await.unwrap();
    (a.id, v.version)
}

// AC-08: map one agent output into the next; two child runs are produced.
#[tokio::test]
async fn agent_output_maps_into_next_agent() {
    let pool = fresh_pool().await;
    let model = seeded_model(&pool).await;
    let str_obj = json!({ "type": "object", "required": ["value"], "properties": { "value": { "type": "string" } }, "additionalProperties": true });
    let (a, av) = publish_agent(&pool, "A", str_obj.clone(), str_obj.clone(), &model).await;
    let (b, bv) = publish_agent(&pool, "B", str_obj.clone(), str_obj.clone(), &model).await;

    let wf = json!({
        "name": "Chain",
        "inputSchema": { "type": "object", "properties": { "value": { "type": "string" } }, "additionalProperties": true },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "nodes": [
            { "id": "input", "type": "input" },
            { "id": "a", "type": "agent", "agent": { "id": a, "version": av } },
            { "id": "b", "type": "agent", "agent": { "id": b, "version": bv } },
            { "id": "output", "type": "output" }
        ],
        "edges": [
            { "id": "e1", "from": { "nodeId": "input", "path": "/value" }, "to": { "nodeId": "a", "port": "value" } },
            { "id": "e2", "from": { "nodeId": "a", "path": "/value" }, "to": { "nodeId": "b", "port": "value" } },
            { "id": "e3", "from": { "nodeId": "b" }, "to": { "nodeId": "output" } }
        ],
        "maxConcurrency": 4
    });

    let detail = run_workflow(&pool, wf, json!({ "value": "hello" })).await;
    assert_eq!(detail.status, "succeeded", "error: {:?}", detail.error);
    assert!(detail.output.as_ref().unwrap().get("value").is_some());

    // Two child agent runs linked to the workflow run.
    let children = store::list_child_runs(&pool, &detail.id).await.unwrap();
    assert_eq!(children.len(), 2);
}

// AC-08: cycles are rejected at compile.
#[test]
fn cycles_are_rejected() {
    let wf = json!({
        "nodes": [
            { "id": "input", "type": "input" },
            { "id": "n1", "type": "transform" },
            { "id": "n2", "type": "transform" },
            { "id": "output", "type": "output" }
        ],
        "edges": [
            { "id": "e0", "from": { "nodeId": "input" }, "to": { "nodeId": "n1" } },
            { "id": "e1", "from": { "nodeId": "n1" }, "to": { "nodeId": "n2" } },
            { "id": "e2", "from": { "nodeId": "n2" }, "to": { "nodeId": "n1" } },
            { "id": "e3", "from": { "nodeId": "n2" }, "to": { "nodeId": "output" } }
        ]
    });
    let (compiled, result) = compile(&wf);
    assert!(compiled.is_none());
    assert!(result.issues.iter().any(|i| i.message.contains("cycle")));
}

// AC-08: a mapping with incompatible types is rejected (needs resolved schemas).
#[tokio::test]
async fn type_mismatch_is_rejected() {
    let pool = fresh_pool().await;
    let model = seeded_model(&pool).await;
    let num_in = json!({ "type": "object", "required": ["score"], "properties": { "score": { "type": "number" } } });
    let (agent, av) = publish_agent(&pool, "Scorer", num_in, json!({ "type": "object", "additionalProperties": true }), &model).await;

    // Workflow input declares score as a STRING; agent expects a NUMBER.
    let wf = json!({
        "name": "Mismatch",
        "inputSchema": { "type": "object", "properties": { "score": { "type": "string" } } },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "nodes": [
            { "id": "input", "type": "input" },
            { "id": "s", "type": "agent", "agent": { "id": agent, "version": av } },
            { "id": "output", "type": "output" }
        ],
        "edges": [
            { "id": "e1", "from": { "nodeId": "input", "path": "/score" }, "to": { "nodeId": "s", "port": "score" } },
            { "id": "e2", "from": { "nodeId": "s" }, "to": { "nodeId": "output" } }
        ]
    });
    let errors = schema_check(&pool, &wf).await;
    assert!(errors.iter().any(|e| e.message.contains("type mismatch")), "expected a type-mismatch error, got {errors:?}");
}

fn branch_workflow() -> Value {
    json!({
        "name": "Gate",
        "inputSchema": { "type": "object", "properties": { "score": { "type": "number" } } },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "nodes": [
            { "id": "input", "type": "input" },
            { "id": "gate", "type": "condition", "config": { "expression": "score >= 0.8" } },
            { "id": "pass", "type": "transform", "config": { "mapping": { "result": { "literal": "pass" } } } },
            { "id": "fail", "type": "transform", "config": { "mapping": { "result": { "literal": "fail" } } } },
            { "id": "output", "type": "output" }
        ],
        "edges": [
            { "id": "e1", "from": { "nodeId": "input", "path": "/score" }, "to": { "nodeId": "gate", "port": "score" } },
            { "id": "e2", "from": { "nodeId": "gate" }, "to": { "nodeId": "pass" }, "branch": "true" },
            { "id": "e3", "from": { "nodeId": "gate" }, "to": { "nodeId": "fail" }, "branch": "false" },
            { "id": "e4", "from": { "nodeId": "pass" }, "to": { "nodeId": "output" } },
            { "id": "e5", "from": { "nodeId": "fail" }, "to": { "nodeId": "output" } }
        ],
        "maxConcurrency": 4
    })
}

// AC-08: true branch activates the correct path; the false path is skipped and
// the join (output) proceeds on the active branch.
#[tokio::test]
async fn true_branch_activates_and_join_skips_other() {
    let pool = fresh_pool().await;
    let detail = run_workflow(&pool, branch_workflow(), json!({ "score": 0.9 })).await;
    assert_eq!(detail.status, "succeeded", "error: {:?}", detail.error);
    assert_eq!(detail.output.unwrap().pointer("/result").unwrap().as_str().unwrap(), "pass");

    let kinds: Vec<String> = store::list_run_events(&pool, &detail.id, 0).await.unwrap().into_iter().map(|e| e.kind).collect();
    assert!(kinds.iter().any(|k| k == "node.skipped"), "the false branch should be skipped");
}

#[tokio::test]
async fn false_branch_activates_correct_path() {
    let pool = fresh_pool().await;
    let detail = run_workflow(&pool, branch_workflow(), json!({ "score": 0.5 })).await;
    assert_eq!(detail.status, "succeeded");
    assert_eq!(detail.output.unwrap().pointer("/result").unwrap().as_str().unwrap(), "fail");
}

/// Fan-out → fan-in: one input feeds three agents in parallel, each mapped to a
/// distinct output port. Tests both execution models.
fn fanout_workflow(agents: &[(String, String)], max_concurrency: u64) -> Value {
    let str_obj = json!({ "type": "object", "required": ["value"], "properties": { "value": { "type": "string" } }, "additionalProperties": true });
    let ports = ["a", "b", "c"];
    let nodes: Vec<Value> = std::iter::once(json!({ "id": "input", "type": "input" }))
        .chain(agents.iter().enumerate().map(|(i, (id, v))| json!({ "id": ports[i], "type": "agent", "agent": { "id": id, "version": v } })))
        .chain(std::iter::once(json!({ "id": "output", "type": "output" })))
        .collect();
    let mut edges = Vec::new();
    for (i, port) in ports.iter().enumerate().take(agents.len()) {
        edges.push(json!({ "id": format!("in_{i}"), "from": { "nodeId": "input", "path": "/value" }, "to": { "nodeId": port, "port": "value" } }));
        edges.push(json!({ "id": format!("out_{i}"), "from": { "nodeId": port, "path": "/value" }, "to": { "nodeId": "output", "port": port } }));
    }
    json!({
        "name": "Fanout",
        "inputSchema": { "type": "object", "properties": { "value": { "type": "string" } } },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "nodes": nodes,
        "edges": edges,
        "maxConcurrency": max_concurrency,
        "_": str_obj, // keep schema handy; ignored
    })
}

async fn run_fanout(max_concurrency: u64) {
    let pool = fresh_pool().await;
    let model = seeded_model(&pool).await;
    let str_obj = json!({ "type": "object", "required": ["value"], "properties": { "value": { "type": "string" } }, "additionalProperties": true });
    let mut agents = Vec::new();
    for name in ["A", "B", "C"] {
        agents.push(publish_agent(&pool, name, str_obj.clone(), str_obj.clone(), &model).await);
    }
    let detail = run_workflow(&pool, fanout_workflow(&agents, max_concurrency), json!({ "value": "x" })).await;
    assert_eq!(detail.status, "succeeded", "maxConcurrency={max_concurrency}, error: {:?}", detail.error);
    let out = detail.output.unwrap();
    assert!(out.get("a").is_some() && out.get("b").is_some() && out.get("c").is_some(), "all three branches must contribute");
    assert_eq!(store::list_child_runs(&pool, &detail.id).await.unwrap().len(), 3);
}

// The seeded "Research pipeline" workflow runs end to end (what the UI does).
#[tokio::test]
async fn seeded_research_pipeline_runs() {
    let pool = fresh_pool().await;
    seed::seed_if_empty(&pool).await.unwrap();
    let wfs = registry::list(&pool, Some(ResourceKind::Workflow), None, None).await.unwrap();
    assert_eq!(wfs.len(), 1, "expected the seeded workflow");
    let body = registry::get(&pool, &wfs[0].id).await.unwrap().body;
    // Rich run input (text + files + URLs) flows to the start node and chains on.
    let input = json!({
        "text": "summarize this",
        "files": [{ "artifactId": "art_x", "name": "notes.txt", "mimeType": "text/plain" }],
        "urls": ["https://example.com/report"]
    });
    let detail = run_workflow(&pool, body, input).await;
    assert_eq!(detail.status, "succeeded", "error: {:?}", detail.error);
}

// A failing agent node surfaces the child run's real error (not a generic one).
#[tokio::test]
async fn agent_node_failure_surfaces_root_cause() {
    let pool = fresh_pool().await;
    let model = seeded_model(&pool).await;
    // Agent requires "needed"; the workflow feeds it the wrong field.
    let strict_in = json!({ "type": "object", "required": ["needed"], "properties": { "needed": { "type": "string" } }, "additionalProperties": false });
    let (agent, av) = publish_agent(&pool, "Strict", strict_in, json!({ "type": "object", "additionalProperties": true }), &model).await;

    let wf = json!({
        "name": "Broken",
        "inputSchema": { "type": "object", "properties": { "text": { "type": "string" } } },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "nodes": [
            { "id": "input", "type": "input" },
            { "id": "s", "type": "agent", "agent": { "id": agent, "version": av } },
            { "id": "output", "type": "output" }
        ],
        "edges": [
            { "id": "e1", "from": { "nodeId": "input", "path": "/text" }, "to": { "nodeId": "s", "port": "text" } },
            { "id": "e2", "from": { "nodeId": "s" }, "to": { "nodeId": "output" } }
        ],
        "maxConcurrency": 4
    });
    let detail = run_workflow(&pool, wf, json!({ "text": "hi" })).await;
    assert_eq!(detail.status, "failed");
    // The workflow's terminal error carries the child's real code + message.
    let err = detail.error.unwrap();
    assert_eq!(err.pointer("/code").unwrap().as_str().unwrap(), "input_invalid");
    assert!(err.pointer("/message").unwrap().as_str().unwrap().contains("schema validation"));
}

// A node explicitly marked start receives the workflow input; marked finish
// produces the workflow output — no input/output nodes required.
#[tokio::test]
async fn marked_start_agent_receives_input() {
    let pool = fresh_pool().await;
    let model = seeded_model(&pool).await;
    let permissive = json!({ "type": "object", "additionalProperties": true });
    let out_schema = json!({ "type": "object", "required": ["summary"], "properties": { "summary": { "type": "string" } }, "additionalProperties": true });
    let (agent, av) = publish_agent(&pool, "Solo", permissive, out_schema, &model).await;

    let wf = json!({
        "name": "Solo pipeline",
        "inputSchema": { "type": "object", "additionalProperties": true },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "nodes": [ { "id": "a", "type": "agent", "agent": { "id": agent, "version": av }, "start": true, "finish": true } ],
        "edges": [],
        "maxConcurrency": 1
    });
    let detail = run_workflow(&pool, wf, json!({ "text": "hello" })).await;
    assert_eq!(detail.status, "succeeded", "error: {:?}", detail.error);
    assert!(detail.output.unwrap().get("summary").is_some());
}

// Regression: an agent with a STRICT input schema (additionalProperties:false,
// no `text`) used as a start node fed the run input {text} must still run — the
// workflow tolerates the extra field rather than failing validation.
#[tokio::test]
async fn strict_agent_start_tolerates_extra_input() {
    let pool = fresh_pool().await;
    let model = seeded_model(&pool).await;
    // Mimics an agent made from the old template: empty, strict input schema.
    let strict_in = json!({ "type": "object", "properties": {}, "additionalProperties": false });
    let out = json!({ "type": "object", "additionalProperties": true });
    let (agent, av) = publish_agent(&pool, "Strict start", strict_in, out, &model).await;

    let wf = json!({
        "name": "Strict start pipeline",
        "inputSchema": { "type": "object", "additionalProperties": true },
        "outputSchema": { "type": "object", "additionalProperties": true },
        "nodes": [ { "id": "agent-1", "type": "agent", "agent": { "id": agent, "version": av }, "start": true, "finish": true } ],
        "edges": [],
        "maxConcurrency": 1
    });
    // Exactly the input the playground sends.
    let detail = run_workflow(&pool, wf, json!({ "text": "hello", "files": [], "urls": [] })).await;
    assert_eq!(detail.status, "succeeded", "error: {:?}", detail.error);
}

// Concurrent execution model: three independent agents run in one wave.
#[tokio::test]
async fn concurrent_fanout_executes_all_branches() {
    run_fanout(3).await;
}

// Sequential execution model: maxConcurrency = 1 runs one node at a time.
#[tokio::test]
async fn sequential_fanout_executes_all_branches() {
    run_fanout(1).await;
}
