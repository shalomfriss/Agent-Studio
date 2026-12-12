//! Cross-resource reference discovery + health.
//!
//! Resources point at each other by id (an agent references skills/tools/model/
//! evaluators/knowledge; a skill references skills; a workflow references
//! agents). Deleting a resource can leave a dangling reference — the referencing
//! resource is then "broken" and must be disabled until the user removes or
//! re-adds the missing dependency.

use crate::contracts::ResourceKind;
use serde::Serialize;
use serde_json::Value;

/// A reference from a resource body to another resource.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefHit {
    /// The referenced resource id.
    pub id: String,
    /// Where in the body it appears (for inline fix UI), e.g. "/skills/0".
    pub path: String,
    /// What kind of thing this reference is (skill, tool, model, …).
    pub rel: String,
}

/// Collect every resource-id reference in `body` for the given `kind`.
pub fn collect_refs(kind: ResourceKind, body: &Value) -> Vec<RefHit> {
    let mut out = Vec::new();
    match kind {
        ResourceKind::Agent => {
            if let Some(id) = body.pointer("/model/profileId").and_then(|v| v.as_str()) {
                push(&mut out, id, "/model/profileId", "model");
            }
            array_ids(&mut out, body, "skills", "skill");
            array_ids(&mut out, body, "tools", "tool");
            array_ids(&mut out, body, "mcpServers", "mcp");
            array_ids(&mut out, body, "evaluators", "evaluator");
            if let Some(sources) = body.pointer("/context/sources").and_then(|v| v.as_array()) {
                for (i, s) in sources.iter().enumerate() {
                    if let Some(id) = s.get("id").and_then(|v| v.as_str()) {
                        push(&mut out, id, &format!("/context/sources/{i}"), "knowledge");
                    }
                }
            }
        }
        ResourceKind::Skill => {
            array_ids(&mut out, body, "dependencies", "skill");
        }
        ResourceKind::Workflow => {
            if let Some(nodes) = body.get("nodes").and_then(|v| v.as_array()) {
                for (i, n) in nodes.iter().enumerate() {
                    if n.get("type").and_then(|v| v.as_str()) == Some("agent") {
                        if let Some(id) = n.pointer("/agent/id").and_then(|v| v.as_str()) {
                            push(&mut out, id, &format!("/nodes/{i}/agent"), "agent");
                        }
                    }
                }
            }
        }
        // Tools, models, evaluators, knowledge and MCP are leaves.
        _ => {}
    }
    out
}

fn array_ids(out: &mut Vec<RefHit>, body: &Value, field: &str, rel: &str) {
    if let Some(items) = body.get(field).and_then(|v| v.as_array()) {
        for (i, item) in items.iter().enumerate() {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                push(out, id, &format!("/{field}/{i}"), rel);
            }
        }
    }
}

fn push(out: &mut Vec<RefHit>, id: &str, path: &str, rel: &str) {
    if !id.trim().is_empty() {
        out.push(RefHit { id: id.to_string(), path: path.to_string(), rel: rel.to_string() });
    }
}

/// A missing dependency: a reference whose target no longer exists.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingRef {
    pub id: String,
    pub path: String,
    pub rel: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthReport {
    pub ok: bool,
    pub missing: Vec<MissingRef>,
}
