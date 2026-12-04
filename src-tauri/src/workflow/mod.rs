//! Workflow compilation, type checking and execution.

pub mod compile;
pub mod engine;

use crate::error::FieldError;
use crate::registry;
use crate::registry::validate::ValidationResult;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashMap;

/// Structural (sync) validation used by the registry validator.
pub fn validate(body: &Value) -> ValidationResult {
    compile::compile(body).1
}

/// Agent references across the graph, for dependency pinning at publish.
pub fn agent_refs(body: &Value) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    if let Some(nodes) = body.get("nodes").and_then(|n| n.as_array()) {
        for n in nodes {
            if n.get("type").and_then(|v| v.as_str()) == Some("agent") {
                if let Some(a) = n.get("agent") {
                    if let Some(id) = a.get("id").and_then(|v| v.as_str()) {
                        let ver = a.get("version").and_then(|v| v.as_str()).map(str::to_string);
                        out.push((id.to_string(), ver));
                    }
                }
            }
        }
    }
    out
}

/// Schema-aware edge type check (spec §8 "require an explicit transform for
/// incompatible schemas"). Resolves agent node schemas and flags edges that map
/// a known primitive type onto an incompatible one. Returns field errors.
pub async fn schema_check(pool: &SqlitePool, body: &Value) -> Vec<FieldError> {
    let (compiled, _) = compile::compile(body);
    let Some(wf) = compiled else { return Vec::new() };

    // Build per-node input/output schemas.
    let mut out_schema: HashMap<String, Value> = HashMap::new();
    let mut in_schema: HashMap<String, Value> = HashMap::new();
    let wf_in = body.get("inputSchema").cloned().unwrap_or(Value::Null);
    let wf_out = body.get("outputSchema").cloned().unwrap_or(Value::Null);

    for node in &wf.nodes {
        match node.node_type.as_str() {
            "input" => {
                out_schema.insert(node.id.clone(), wf_in.clone());
            }
            "output" => {
                in_schema.insert(node.id.clone(), wf_out.clone());
            }
            "condition" => {
                out_schema.insert(node.id.clone(), serde_json::json!({ "type": "object", "properties": { "result": { "type": "boolean" } } }));
            }
            "agent" => {
                if let Some(a) = &node.agent {
                    if let Ok(Some(ab)) = registry::get_published_body(pool, &a.id, a.version.as_deref()).await {
                        in_schema.insert(node.id.clone(), ab.get("inputSchema").cloned().unwrap_or(Value::Null));
                        out_schema.insert(node.id.clone(), ab.get("outputSchema").cloned().unwrap_or(Value::Null));
                    }
                }
            }
            _ => {} // transform output is dynamic; skip type-checking around it
        }
    }

    let mut errors = Vec::new();
    for (i, e) in wf.edges.iter().enumerate() {
        let src_type = out_schema.get(&e.from.node_id).and_then(|s| type_at(s, e.from.path.as_deref()));
        let tgt_type = e.to.port.as_deref().and_then(|port| {
            in_schema.get(&e.to.node_id).and_then(|s| type_at(s, Some(&format!("/{port}"))))
        });
        if let (Some(a), Some(b)) = (src_type, tgt_type) {
            if !compatible(&a, &b) {
                errors.push(FieldError {
                    path: format!("/edges/{i}"),
                    message: format!("type mismatch: source '{a}' into '{b}' port — add a transform node"),
                });
            }
        }
    }
    errors
}

/// Resolve the declared `type` at a JSON-pointer-ish path within a schema.
fn type_at(schema: &Value, path: Option<&str>) -> Option<String> {
    let mut current = schema;
    if let Some(p) = path {
        for token in p.split('/').filter(|t| !t.is_empty()) {
            if token.chars().all(|c| c.is_ascii_digit()) {
                current = current.get("items")?;
            } else {
                current = current.get("properties")?.get(token)?;
            }
        }
    }
    current.get("type").and_then(|t| t.as_str()).map(str::to_string)
}

fn compatible(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    // number/integer are interchangeable.
    matches!((a, b), ("number", "integer") | ("integer", "number"))
}
