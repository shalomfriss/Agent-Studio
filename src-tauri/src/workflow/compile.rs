//! Workflow compilation + structural validation (spec §8 "Graph validation").
//!
//! Compile requires unique node/edge ids, one entry, a reachable terminal
//! output, valid ports, branch edges only from conditions, and no cycles.
//! Type-compatibility of mappings is checked separately (schema-aware, see
//! `schema_check`) because it needs resolved agent schemas.

use crate::registry::validate::{Issue, Severity, ValidationResult};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub agent: Option<AgentRef>,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub error_policy: Option<String>, // "fail_fast" | "continue"
    /// Entry node: runs first and receives the workflow input.
    #[serde(default)]
    pub start: bool,
    /// Terminal node: its output becomes the workflow output.
    #[serde(default)]
    pub finish: bool,
}

impl Node {
    /// Entry node — explicitly marked, or an input node by convention.
    pub fn is_start(&self) -> bool {
        self.start || self.node_type == "input"
    }
    /// Terminal node — explicitly marked, or an output node by convention.
    pub fn is_finish(&self) -> bool {
        self.finish || self.node_type == "output"
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AgentRef {
    pub id: String,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub id: String,
    pub from: EdgeFrom,
    pub to: EdgeTo,
    #[serde(default)]
    pub branch: Option<String>, // "true" | "false"
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeFrom {
    pub node_id: String,
    #[serde(default)]
    pub port: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeTo {
    pub node_id: String,
    #[serde(default)]
    pub port: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CompiledWorkflow {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub input_schema: Value,
    pub output_schema: Value,
    pub max_concurrency: u32,
    pub order: Vec<String>, // topological order of node ids
}

impl CompiledWorkflow {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn incoming<'a>(&'a self, node_id: &'a str) -> impl Iterator<Item = &'a Edge> {
        self.edges.iter().filter(move |e| e.to.node_id == node_id)
    }
    pub fn outgoing<'a>(&'a self, node_id: &'a str) -> impl Iterator<Item = &'a Edge> {
        self.edges.iter().filter(move |e| e.from.node_id == node_id)
    }
}

const NODE_TYPES: &[&str] = &["input", "output", "agent", "condition", "transform"];

/// Parse + structurally validate. Returns issues; `Ok` compiled form only when
/// there are no errors.
pub fn compile(body: &Value) -> (Option<CompiledWorkflow>, ValidationResult) {
    let mut issues: Vec<Issue> = Vec::new();
    let err = |issues: &mut Vec<Issue>, path: &str, msg: &str| {
        issues.push(Issue { path: path.into(), message: msg.into(), severity: Severity::Error });
    };

    let nodes: Vec<Node> = match serde_json::from_value(body.get("nodes").cloned().unwrap_or(Value::Array(vec![]))) {
        Ok(n) => n,
        Err(e) => {
            err(&mut issues, "/nodes", &format!("malformed nodes: {e}"));
            return (None, finish(issues));
        }
    };
    let edges: Vec<Edge> = match serde_json::from_value(body.get("edges").cloned().unwrap_or(Value::Array(vec![]))) {
        Ok(e) => e,
        Err(e) => {
            err(&mut issues, "/edges", &format!("malformed edges: {e}"));
            return (None, finish(issues));
        }
    };

    // Unique node / edge ids.
    let mut seen_nodes = HashSet::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.id.is_empty() {
            err(&mut issues, &format!("/nodes/{i}/id"), "node id is required");
        } else if !seen_nodes.insert(n.id.clone()) {
            err(&mut issues, &format!("/nodes/{i}/id"), &format!("duplicate node id '{}'", n.id));
        }
        if !NODE_TYPES.contains(&n.node_type.as_str()) {
            err(&mut issues, &format!("/nodes/{i}/type"), &format!("unknown node type '{}'", n.node_type));
        }
        if n.node_type == "agent" && n.agent.is_none() {
            err(&mut issues, &format!("/nodes/{i}/agent"), "agent node requires an agent reference");
        }
        if n.node_type == "condition" && expression(&n.config).is_none() {
            err(&mut issues, &format!("/nodes/{i}/config"), "condition node requires a parseable config.expression");
        }
    }
    let mut seen_edges = HashSet::new();
    for (i, e) in edges.iter().enumerate() {
        if !seen_edges.insert(e.id.clone()) {
            err(&mut issues, &format!("/edges/{i}/id"), &format!("duplicate edge id '{}'", e.id));
        }
        if !seen_nodes.contains(&e.from.node_id) {
            err(&mut issues, &format!("/edges/{i}/from"), &format!("edge from unknown node '{}'", e.from.node_id));
        }
        if !seen_nodes.contains(&e.to.node_id) {
            err(&mut issues, &format!("/edges/{i}/to"), &format!("edge to unknown node '{}'", e.to.node_id));
        }
    }

    // Entry / terminal — a workflow needs a start (where it begins + receives
    // input) and a finish (whose output is the result). Input/output node types
    // count implicitly, so existing graphs stay valid.
    let starts = nodes.iter().filter(|n| n.is_start()).count();
    let finishes = nodes.iter().filter(|n| n.is_finish()).count();
    if starts == 0 {
        err(&mut issues, "/nodes", "mark a node as the start (or add an input node)");
    }
    if finishes == 0 {
        err(&mut issues, "/nodes", "mark a node as the finish (or add an output node)");
    }

    // Branch edges only from condition nodes; conditions need true + false.
    let node_type: HashMap<&str, &str> = nodes.iter().map(|n| (n.id.as_str(), n.node_type.as_str())).collect();
    for (i, e) in edges.iter().enumerate() {
        let from_type = node_type.get(e.from.node_id.as_str()).copied().unwrap_or("");
        match (&e.branch, from_type) {
            (Some(b), "condition") if b == "true" || b == "false" => {}
            (Some(_), "condition") => err(&mut issues, &format!("/edges/{i}/branch"), "branch must be 'true' or 'false'"),
            (Some(_), _) => err(&mut issues, &format!("/edges/{i}/branch"), "only condition nodes have branch edges"),
            (None, "condition") => err(&mut issues, &format!("/edges/{i}/branch"), "edges from a condition must be labelled 'true' or 'false'"),
            (None, _) => {}
        }
    }

    // Output node must have an incoming edge.
    for (i, n) in nodes.iter().enumerate() {
        if n.node_type == "output" && edges.iter().all(|e| e.to.node_id != n.id) {
            err(&mut issues, &format!("/nodes/{i}"), "output node has no incoming edge");
        }
    }

    // Reject duplicate producers for the same scalar target port (unless the
    // target is an output/join collecting multiple — we keep it strict for MVP).
    let mut target_ports: HashMap<(String, String), usize> = HashMap::new();
    for e in &edges {
        let port = e.to.port.clone().unwrap_or_default();
        *target_ports.entry((e.to.node_id.clone(), port)).or_insert(0) += 1;
    }
    for ((node, port), count) in &target_ports {
        if *count > 1 && !port.is_empty() {
            if node_type.get(node.as_str()).copied() != Some("output") {
                err(
                    &mut issues,
                    "/edges",
                    &format!("port '{port}' on node '{node}' has {count} producers; merge explicitly"),
                );
            }
        }
    }

    // Cycle detection + topological order.
    let order = match topo_order(&nodes, &edges) {
        Ok(o) => o,
        Err(_) => {
            err(&mut issues, "/edges", "workflow graph contains a cycle (not allowed in MVP)");
            Vec::new()
        }
    };

    let result = finish(issues);
    if result.has_errors() {
        return (None, result);
    }

    let compiled = CompiledWorkflow {
        nodes,
        edges,
        input_schema: body.get("inputSchema").cloned().unwrap_or(Value::Null),
        output_schema: body.get("outputSchema").cloned().unwrap_or(Value::Null),
        max_concurrency: body.get("maxConcurrency").and_then(|v| v.as_u64()).unwrap_or(4) as u32,
        order,
    };
    (Some(compiled), result)
}

fn finish(issues: Vec<Issue>) -> ValidationResult {
    let ok = !issues.iter().any(|i| i.severity == Severity::Error);
    ValidationResult { ok, issues }
}

/// Kahn's algorithm; Err on cycle.
fn topo_order(nodes: &[Node], edges: &[Edge]) -> Result<Vec<String>, ()> {
    let mut indeg: HashMap<String, usize> = nodes.iter().map(|n| (n.id.clone(), 0)).collect();
    for e in edges {
        if let Some(d) = indeg.get_mut(&e.to.node_id) {
            *d += 1;
        }
    }
    let mut queue: Vec<String> = indeg.iter().filter(|(_, d)| **d == 0).map(|(id, _)| id.clone()).collect();
    queue.sort();
    let mut order = Vec::new();
    while let Some(id) = queue.pop() {
        order.push(id.clone());
        for e in edges.iter().filter(|e| e.from.node_id == id) {
            if let Some(d) = indeg.get_mut(&e.to.node_id) {
                *d -= 1;
                if *d == 0 {
                    queue.push(e.to.node_id.clone());
                }
            }
        }
    }
    if order.len() == nodes.len() {
        Ok(order)
    } else {
        Err(())
    }
}

/// A restricted condition predicate: `IDENT OP VALUE` where OP is a comparison.
/// Never evaluates arbitrary source code (spec §8).
pub struct Predicate {
    pub field: String,
    pub op: String,
    pub value: Value,
}

pub fn expression(config: &Value) -> Option<Predicate> {
    let expr = config.get("expression").and_then(|v| v.as_str())?;
    parse_predicate(expr)
}

pub fn parse_predicate(expr: &str) -> Option<Predicate> {
    // Order matters: match two-char operators first.
    for op in [">=", "<=", "==", "!=", ">", "<"] {
        if let Some(idx) = expr.find(op) {
            let field = expr[..idx].trim().to_string();
            let rhs = expr[idx + op.len()..].trim();
            if field.is_empty() || rhs.is_empty() {
                return None;
            }
            let value = parse_value(rhs);
            return Some(Predicate { field, op: op.to_string(), value });
        }
    }
    None
}

fn parse_value(s: &str) -> Value {
    if let Ok(n) = s.parse::<f64>() {
        return Value::from(n);
    }
    match s {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(s.trim_matches(['"', '\'']).to_string()),
    }
}
