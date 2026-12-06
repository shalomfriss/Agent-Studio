//! Workflow execution engine (spec §8).
//!
//! A deterministic coordinator: it compiles the graph, then walks nodes in
//! topological order, assembling each node's input from its *active* incoming
//! edges, running the node, and persisting state before releasing descendants.
//! Conditions activate exactly one labelled branch; nodes whose incoming edges
//! are all inactive are skipped; a node fed by multiple edges proceeds on
//! whichever predecessors are active (join handles skipped branches).

use crate::registry;
use crate::runtime::approvals::ApprovalRegistry;
use crate::runtime::events::{EventEmitter, EventSink};
use crate::runtime::store::{self, RunStatus, TerminalError, Usage};
use crate::runtime::{self, redact, RunControl, RunDeps, RunParams};
use crate::util;
use crate::workflow::compile::{compile, parse_predicate, Edge, Node};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Arc;

enum Outcome {
    Completed(Value),
    Skipped,
    Failed(TerminalError),
}

pub struct WorkflowParams {
    pub run_id: String,
    pub workflow_id: Option<String>,
    pub workflow_version: Option<String>,
    pub snapshot: Value,
    pub input: Value,
}

/// Execute a workflow run to a terminal state.
pub async fn execute_workflow(
    pool: SqlitePool,
    params: WorkflowParams,
    control: Arc<RunControl>,
    emitter: Option<Arc<dyn EventEmitter>>,
    approvals: Arc<ApprovalRegistry>,
    secret_values: Vec<String>,
) {
    let run_id = params.run_id.clone();
    let sink = EventSink::new(pool.clone(), run_id.clone(), emitter.clone());
    let started = util::now_rfc3339();
    let mut usage = Usage {
        turns: 0, max_turns: 0, tool_calls: 0, max_tool_calls: 0,
        input_tokens: 0, output_tokens: 0, max_input_tokens: 0, max_output_tokens: 0,
        elapsed_ms: 0, timeout_ms: 0,
    };

    store::set_status(&pool, &run_id, RunStatus::Running).await.ok();
    sink.emit("workflow.started", json!({ "workflowId": params.workflow_id, "name": params.snapshot.get("name") })).await.ok();

    let (compiled, result) = compile(&params.snapshot);
    let Some(wf) = compiled else {
        let msg = result.issues.iter().map(|i| format!("{}: {}", i.path, i.message)).collect::<Vec<_>>().join("; ");
        let err = TerminalError { code: "workflow_invalid".into(), message: msg };
        store::finish_run(&pool, &run_id, RunStatus::Failed, None, Some(&err), &usage, &util::now_rfc3339()).await.ok();
        sink.emit("workflow.status", json!({ "status": "failed", "error": err })).await.ok();
        return;
    };

    let mut state: HashMap<String, Outcome> = HashMap::new();
    let mut branch: HashMap<String, bool> = HashMap::new();
    let mut workflow_output: Option<Value> = None;
    let mut terminal: Option<(RunStatus, Option<TerminalError>)> = None;

    // Bounded-concurrency wave scheduler. Each wave runs every *ready* node (all
    // predecessors settled) at once, up to maxConcurrency in flight — so
    // independent branches execute in parallel. maxConcurrency = 1 gives
    // deterministic sequential execution. Nodes within a wave are independent by
    // construction (a ready node's predecessors are all already settled), so
    // state is applied after the wave with no cross-node races.
    let max_conc = (wf.max_concurrency.max(1)) as usize;

    'scheduler: loop {
        if control.is_canceled() {
            terminal = Some((RunStatus::Canceled, Some(TerminalError { code: "canceled".into(), message: "workflow canceled".into() })));
            break;
        }

        // Ready = not yet settled and every predecessor settled.
        let ready: Vec<&Node> = wf
            .nodes
            .iter()
            .filter(|n| !state.contains_key(&n.id) && wf.incoming(&n.id).all(|e| state.contains_key(&e.from.node_id)))
            .collect();
        if ready.is_empty() {
            break; // everything settled (or nothing left to do)
        }

        // Separate skips (no active incoming) from runnable nodes.
        let mut runnable: Vec<(&Node, Value)> = Vec::new();
        for node in ready {
            let incoming: Vec<&Edge> = wf.incoming(&node.id).collect();
            let active: Vec<&Edge> = incoming.iter().copied().filter(|e| edge_active(e, &state, &branch)).collect();
            if !node.is_start() && !incoming.is_empty() && active.is_empty() {
                state.insert(node.id.clone(), Outcome::Skipped);
                sink.emit("node.skipped", json!({ "nodeId": node.id, "type": node.node_type })).await.ok();
            } else {
                // Start nodes receive the workflow input; active edges merge on top.
                let mut assembled = assemble_input(&active, &state);
                if node.is_start() {
                    assembled = merge_objects(params.input.clone(), assembled);
                }
                runnable.push((node, assembled));
            }
        }
        if runnable.is_empty() {
            continue; // this wave only produced skips; re-evaluate readiness
        }

        // Run the wave concurrently, bounded by maxConcurrency. Capture shared
        // state by reference (Copy) so it survives across waves; only the
        // per-node `assembled` input and a cloned emitter move into each future.
        use futures::StreamExt;
        let sink_ref = &sink;
        let pool_ref = &pool;
        let params_ref = &params;
        let control_ref = &control;
        let approvals_ref = &approvals;
        let secrets_ref: &[String] = &secret_values;
        let run_id_ref: &str = &run_id;
        let mut futs = Vec::with_capacity(runnable.len());
        for (node, assembled) in runnable {
            let emitter = emitter.clone();
            // Pre-create the child run id for agent nodes so node.started carries
            // it — lets the UI stream the child's model/tool/eval events live.
            let child_id = if node.node_type == "agent" { Some(util::new_id("run")) } else { None };
            futs.push(async move {
                sink_ref
                    .emit("node.started", json!({ "nodeId": node.id, "type": node.node_type, "label": node.label, "childRunId": child_id }))
                    .await
                    .ok();
                let (outcome, child) =
                    run_node(pool_ref, node, params_ref, &assembled, control_ref, emitter, approvals_ref, secrets_ref, run_id_ref, child_id.clone()).await;
                (node.id.clone(), node.node_type.clone(), outcome, child)
            });
        }
        let results: Vec<(String, String, Outcome, Option<String>)> =
            futures::stream::iter(futs).buffer_unordered(max_conc).collect().await;

        // Apply results after the wave settles.
        for (id, node_type, outcome, child_run_id) in results {
            match outcome {
                Outcome::Completed(out) => {
                    if node_type == "condition" {
                        branch.insert(id.clone(), out.get("result").and_then(|v| v.as_bool()).unwrap_or(false));
                    }
                    if wf.node(&id).map(|n| n.is_finish()).unwrap_or(false) {
                        workflow_output = Some(out.clone());
                    }
                    sink.emit(
                        "node.completed",
                        json!({ "nodeId": id, "type": node_type, "output": redact::redact(&out, &secret_values), "childRunId": child_run_id }),
                    )
                    .await
                    .ok();
                    state.insert(id, Outcome::Completed(out));
                }
                Outcome::Skipped => {
                    state.insert(id, Outcome::Skipped);
                }
                Outcome::Failed(err) => {
                    sink.emit("node.failed", json!({ "nodeId": id, "error": err, "childRunId": child_run_id })).await.ok();
                    let policy = wf.node(&id).and_then(|n| n.error_policy.clone());
                    state.insert(id, Outcome::Failed(err.clone()));
                    if policy.as_deref() != Some("continue") {
                        terminal = Some((RunStatus::Failed, Some(err)));
                        break 'scheduler;
                    }
                }
            }
        }
    }

    usage.elapsed_ms = {
        let _ = &started;
        0
    };
    let (status, output, error) = match terminal {
        Some((s, e)) => (s, None, e),
        None => (RunStatus::Succeeded, workflow_output.clone(), None),
    };
    store::finish_run(&pool, &run_id, status, output.as_ref(), error.as_ref(), &usage, &util::now_rfc3339()).await.ok();
    sink.emit("workflow.status", json!({ "status": status.as_str(), "output": output, "error": error })).await.ok();
}

/// An edge is active when its source completed and (for branch edges) the
/// source condition selected that branch.
fn edge_active(edge: &Edge, state: &HashMap<String, Outcome>, branch: &HashMap<String, bool>) -> bool {
    match state.get(&edge.from.node_id) {
        Some(Outcome::Completed(_)) => match &edge.branch {
            Some(b) => branch.get(&edge.from.node_id).copied() == Some(b == "true"),
            None => true,
        },
        _ => false,
    }
}

/// Relax an agent snapshot's top-level input schema to allow additional
/// properties, so a workflow can feed it a superset without a hard failure.
/// Only touches `additionalProperties: false` on the top-level object schema;
/// declared types and `required` are left intact.
fn relax_additional_properties(body: &mut Value) {
    if let Some(schema) = body.get_mut("inputSchema") {
        if schema.get("type").and_then(|t| t.as_str()) == Some("object") {
            if let Some(obj) = schema.as_object_mut() {
                if obj.get("additionalProperties") == Some(&Value::Bool(false)) {
                    obj.insert("additionalProperties".into(), Value::Bool(true));
                }
            }
        }
    }
}

/// Merge `overlay` object fields over a `base` object (overlay wins). Used to
/// seed start nodes with the workflow input while letting incoming edges override.
fn merge_objects(base: Value, overlay: Value) -> Value {
    match (base, overlay) {
        (Value::Object(mut b), Value::Object(o)) => {
            for (k, v) in o {
                b.insert(k, v);
            }
            Value::Object(b)
        }
        (base, Value::Object(o)) if o.is_empty() => base,
        (_, overlay) => overlay,
    }
}

/// Assemble a node's input object from its active incoming edges.
fn assemble_input(active: &[&Edge], state: &HashMap<String, Outcome>) -> Value {
    let mut obj = Map::new();
    for e in active {
        let Some(Outcome::Completed(src)) = state.get(&e.from.node_id) else { continue };
        let val = match &e.from.path {
            Some(p) if !p.is_empty() => src.pointer(p).cloned().unwrap_or(Value::Null),
            _ => src.clone(),
        };
        match &e.to.port {
            Some(port) if !port.is_empty() => {
                obj.insert(port.clone(), val);
            }
            _ => {
                if let Value::Object(m) = val {
                    for (k, v) in m {
                        obj.insert(k, v);
                    }
                }
            }
        }
    }
    Value::Object(obj)
}

#[allow(clippy::too_many_arguments)]
async fn run_node(
    pool: &SqlitePool,
    node: &Node,
    params: &WorkflowParams,
    assembled: &Value,
    control: &Arc<RunControl>,
    emitter: Option<Arc<dyn EventEmitter>>,
    approvals: &Arc<ApprovalRegistry>,
    secret_values: &[String],
    wf_run_id: &str,
    child_run_id: Option<String>,
) -> (Outcome, Option<String>) {
    match node.node_type.as_str() {
        "input" => {
            match crate::schema::validate_instance(&wf_input_schema(params), &params.input) {
                Ok(()) => (Outcome::Completed(params.input.clone()), None),
                Err(errs) => (Outcome::Failed(terr("input_invalid", &errs_msg(errs))), None),
            }
        }
        "output" => {
            match crate::schema::validate_instance(&wf_output_schema(params), assembled) {
                Ok(()) => (Outcome::Completed(assembled.clone()), None),
                Err(errs) => (Outcome::Failed(terr("output_invalid", &errs_msg(errs))), None),
            }
        }
        "transform" => (Outcome::Completed(apply_transform(&node.config, assembled)), None),
        "condition" => {
            let Some(pred) = node.config.get("expression").and_then(|v| v.as_str()).and_then(parse_predicate) else {
                return (Outcome::Failed(terr("condition_invalid", "unparseable expression")), None);
            };
            let lhs = assembled.get(&pred.field).cloned().unwrap_or(Value::Null);
            let result = eval_predicate(&lhs, &pred.op, &pred.value);
            (Outcome::Completed(json!({ "result": result })), None)
        }
        "agent" => run_agent_node(pool, node, assembled, control, emitter, approvals, secret_values, wf_run_id, child_run_id).await,
        other => (Outcome::Failed(terr("unknown_node", &format!("unknown node type '{other}'"))), None),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_agent_node(
    pool: &SqlitePool,
    node: &Node,
    assembled: &Value,
    control: &Arc<RunControl>,
    emitter: Option<Arc<dyn EventEmitter>>,
    approvals: &Arc<ApprovalRegistry>,
    secret_values: &[String],
    wf_run_id: &str,
    child_run_id: Option<String>,
) -> (Outcome, Option<String>) {
    let Some(agent_ref) = &node.agent else {
        return (Outcome::Failed(terr("agent_missing", "node has no agent reference")), None);
    };
    let mut body = match registry::get_published_body(pool, &agent_ref.id, agent_ref.version.as_deref()).await {
        Ok(Some(b)) => b,
        _ => return (Outcome::Failed(terr("agent_unpublished", "agent node references an unpublished agent")), None),
    };

    // Inside a workflow, nodes feed supersets of what each agent declares (e.g. a
    // start node passes the whole run input). Relax the child's top-level input
    // schema to tolerate extra fields — required fields are still enforced — so an
    // agent with a strict schema still runs on chained input instead of failing.
    relax_additional_properties(&mut body);

    let child_run_id = child_run_id.unwrap_or_else(|| util::new_id("run"));
    let usage = runtime::initial_usage(&body);
    let now = util::now_rfc3339();
    if store::create_run(pool, &child_run_id, Some(&agent_ref.id), agent_ref.version.as_deref(), false, &body, assembled, &usage, &now).await.is_err() {
        return (Outcome::Failed(terr("internal", "could not create child run")), None);
    }
    store::mark_run_lineage(pool, &child_run_id, "agent", Some(wf_run_id), Some(&node.id)).await.ok();

    // Propagate workflow cancellation to the child run.
    let child_control = Arc::new(RunControl::new());
    {
        let wf_control = control.clone();
        let cc = child_control.clone();
        tokio::spawn(async move {
            wf_control.cancelled().await;
            cc.cancel();
        });
    }

    let deps = RunDeps { approvals: approvals.clone(), secret_values: secret_values.to_vec() };
    runtime::execute_run(
        pool.clone(),
        RunParams {
            run_id: child_run_id.clone(),
            agent_id: Some(agent_ref.id.clone()),
            agent_version: agent_ref.version.clone(),
            ephemeral: false,
            snapshot: body,
            input: assembled.clone(),
        },
        child_control,
        emitter,
        deps,
    )
    .await;

    match store::get_run(pool, &child_run_id).await {
        Ok(detail) if detail.status == "succeeded" => {
            (Outcome::Completed(detail.output.unwrap_or(Value::Null)), Some(child_run_id))
        }
        Ok(detail) => {
            // Surface the child run's real error (provider failure, invalid
            // input, evaluation failure, …) rather than a generic message.
            let (code, reason) = detail
                .error
                .as_ref()
                .map(|e| {
                    (
                        e.get("code").and_then(|c| c.as_str()).unwrap_or("agent_node_failed").to_string(),
                        e.get("message").and_then(|m| m.as_str()).unwrap_or(&detail.status).to_string(),
                    )
                })
                .unwrap_or_else(|| ("agent_node_failed".into(), detail.status.clone()));
            (
                Outcome::Failed(TerminalError {
                    code,
                    message: format!("agent node '{}' ({}): {}", node.id, node.label.as_deref().unwrap_or(&node.id), reason),
                }),
                Some(child_run_id),
            )
        }
        Err(e) => (Outcome::Failed(terr("internal", &e.message)), Some(child_run_id)),
    }
}

// --- transforms + predicates -------------------------------------------

/// Allowlisted transform: `config.mapping` maps out keys to either a source path
/// (`{"from": "/a/b"}`) or a literal (`{"literal": <value>}`). No mapping ⇒ pass
/// the assembled input through unchanged.
fn apply_transform(config: &Value, input: &Value) -> Value {
    let Some(mapping) = config.get("mapping").and_then(|m| m.as_object()) else {
        return input.clone();
    };
    let mut out = Map::new();
    for (key, spec) in mapping {
        if let Some(from) = spec.get("from").and_then(|v| v.as_str()) {
            out.insert(key.clone(), input.pointer(from).cloned().unwrap_or(Value::Null));
        } else if let Some(lit) = spec.get("literal") {
            out.insert(key.clone(), lit.clone());
        }
    }
    Value::Object(out)
}

fn eval_predicate(lhs: &Value, op: &str, rhs: &Value) -> bool {
    // Numeric comparison when both sides are numbers; otherwise equality only.
    if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
        return match op {
            ">=" => a >= b,
            "<=" => a <= b,
            ">" => a > b,
            "<" => a < b,
            "==" => (a - b).abs() < f64::EPSILON,
            "!=" => (a - b).abs() >= f64::EPSILON,
            _ => false,
        };
    }
    match op {
        "==" => lhs == rhs,
        "!=" => lhs != rhs,
        _ => false,
    }
}

fn wf_input_schema(params: &WorkflowParams) -> Value {
    params.snapshot.get("inputSchema").cloned().unwrap_or(json!(true))
}
fn wf_output_schema(params: &WorkflowParams) -> Value {
    params.snapshot.get("outputSchema").cloned().unwrap_or(json!(true))
}

fn terr(code: &str, message: &str) -> TerminalError {
    TerminalError { code: code.into(), message: message.into() }
}
fn errs_msg(errs: Vec<crate::error::FieldError>) -> String {
    errs.iter().map(|e| format!("{}: {}", e.path, e.message)).collect::<Vec<_>>().join("; ")
}
