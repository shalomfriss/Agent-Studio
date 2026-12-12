//! Model adapter boundary + deterministic fake adapter.
//!
//! The harness talks to the model through `next_action`: given the full
//! conversation, the granted tools and the output schema, the model either
//! requests one or more tool calls or returns a final answer, with token usage.
//! The FakeModel is fully deterministic so automated tests never need
//! credentials. Real providers live in `providers`.

use crate::runtime::conversation::{Conversation, PendingToolCall};
use crate::runtime::mcp::McpServerConfig;
use serde::Serialize;
use serde_json::{json, Map, Value};

/// A tool the agent has granted, resolved from the pinned tool version plus the
/// per-agent grant (approval policy + scopes).
#[derive(Debug, Clone)]
pub struct GrantedTool {
    pub id: String,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub operation: String,
    pub adapter_ref: String,
    pub approval: String,
    pub scopes: Vec<String>,
    /// When set, this tool is backed by an MCP server: invoking it calls the
    /// tool named by `name` on that server (instead of a local adapter).
    pub mcp_server: Option<McpServerConfig>,
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TurnUsage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[derive(Debug, Clone)]
pub enum ModelDecision {
    /// One or more tool calls the model wants executed this turn.
    ToolCalls { text: Option<String>, calls: Vec<PendingToolCall>, usage: TurnUsage },
    /// A final answer plus a short human-readable summary.
    Final { output: Value, text: String, usage: TurnUsage },
}

/// Deterministic fake model. Behavior (unchanged from earlier milestones):
///  1. If a tool is granted and none has been called yet → request it.
///  2. Otherwise → return a schema-shaped final answer folding in the tool text.
///  3. If input has `"forceRepair": true`, the FIRST final answer is invalid and
///     the repair pass returns a valid one (exercises bounded repair).
pub struct FakeModel;

impl FakeModel {
    pub async fn next_action(
        &self,
        conv: &Conversation,
        tools: &[GrantedTool],
        output_schema: &Value,
    ) -> ModelDecision {
        let input_tokens = estimate_tokens(&format!(
            "{}{}{}",
            conv.instructions,
            conv.input,
            conv.last_tool_result().map(|v| v.to_string()).unwrap_or_default()
        ));

        // Phase 1: call the first granted tool once.
        if !conv.is_repairing() && conv.tool_call_turns() == 0 {
            if let Some(tool) = tools.first() {
                let args = derive_args(&tool.input_schema, &conv.input);
                return ModelDecision::ToolCalls {
                    text: None,
                    calls: vec![PendingToolCall { id: "call_1".into(), tool_id: tool.id.clone(), args }],
                    usage: TurnUsage { input_tokens, output_tokens: 8 },
                };
            }
        }

        // Phase 2: final answer shaped by the output schema.
        let mut output = sample_from_schema(output_schema);
        let evidence = conv
            .last_tool_result()
            .and_then(extract_text)
            .unwrap_or_else(|| "No source material was read.".to_string());
        inject_text(&mut output, &evidence);

        let force_repair = conv.input.get("forceRepair").and_then(|v| v.as_bool()).unwrap_or(false);
        if force_repair && !conv.is_repairing() {
            drop_first_required(&mut output, output_schema);
        }

        let text = "Final answer.".to_string();
        let output_tokens = estimate_tokens(&output.to_string());
        ModelDecision::Final { output, text, usage: TurnUsage { input_tokens, output_tokens } }
    }
}

fn estimate_tokens(s: &str) -> u32 {
    ((s.len() as u32) / 4).max(1)
}

/// Build tool args by filling each declared property from matching input keys.
pub fn derive_args(schema: &Value, input: &Value) -> Value {
    let mut out = Map::new();
    if let Some(props) = schema.get("properties").and_then(|p| p.as_object()) {
        for (key, prop_schema) in props {
            if let Some(v) = input.get(key) {
                out.insert(key.clone(), v.clone());
            } else {
                out.insert(key.clone(), sample_from_schema(prop_schema));
            }
        }
    }
    Value::Object(out)
}

/// Produce a minimal instance that validates against `schema`.
pub fn sample_from_schema(schema: &Value) -> Value {
    match schema.get("type").and_then(|t| t.as_str()) {
        Some("object") => {
            let mut out = Map::new();
            if let Some(props) = schema.get("properties").and_then(|p| p.as_object()) {
                for (key, prop) in props {
                    out.insert(key.clone(), sample_from_schema(prop));
                }
            }
            Value::Object(out)
        }
        Some("array") => {
            let item = schema.get("items").map(sample_from_schema).unwrap_or(Value::String("sample".into()));
            Value::Array(vec![item])
        }
        Some("string") => Value::String("sample".into()),
        Some("integer") | Some("number") => json!(0),
        Some("boolean") => Value::Bool(false),
        Some("null") => Value::Null,
        _ => Value::String("sample".into()),
    }
}

fn extract_text(v: &Value) -> Option<String> {
    if let Some(t) = v.get("text").and_then(|t| t.as_str()) {
        return Some(t.to_string());
    }
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    Some(v.to_string())
}

fn inject_text(value: &mut Value, text: &str) {
    match value {
        Value::Object(map) => {
            for (_k, v) in map.iter_mut() {
                if set_if_stringy(v, text) {
                    return;
                }
            }
        }
        _ => {
            set_if_stringy(value, text);
        }
    }
}

fn set_if_stringy(v: &mut Value, text: &str) -> bool {
    match v {
        Value::String(s) => {
            *s = text.to_string();
            true
        }
        Value::Array(items) => {
            if let Some(Value::String(s)) = items.first_mut() {
                *s = text.to_string();
                return true;
            }
            false
        }
        _ => false,
    }
}

fn drop_first_required(value: &mut Value, schema: &Value) {
    if let (Value::Object(map), Some(reqs)) = (value, schema.get("required").and_then(|r| r.as_array())) {
        if let Some(first) = reqs.first().and_then(|r| r.as_str()) {
            map.remove(first);
        }
    }
}
