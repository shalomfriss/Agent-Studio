//! Tool gateway + local tool adapter.
//!
//! The gateway validates every model-proposed call before anything executes:
//! arguments must match the tool's input schema, and protected (write /
//! destructive) operations cannot run without an approval. Never trust
//! model-supplied permissions. The local adapter is deterministic for tests.

use crate::runtime::model::GrantedTool;
use serde_json::{json, Value};

/// Why a proposed tool call was refused (surfaced as a controlled error, never
/// a silent execution).
#[derive(Debug, Clone)]
pub enum GateDenial {
    NotGranted,
    InvalidArgs(String),
    AdapterUnavailable(String),
    McpFailed(String),
}

impl GateDenial {
    pub fn message(&self) -> String {
        match self {
            GateDenial::NotGranted => "tool is not granted to this agent".into(),
            GateDenial::InvalidArgs(m) => format!("arguments failed schema validation: {m}"),
            GateDenial::AdapterUnavailable(k) => format!("adapter '{k}' is not available in this build"),
            GateDenial::McpFailed(m) => format!("MCP tool call failed: {m}"),
        }
    }
    pub fn code(&self) -> &'static str {
        match self {
            GateDenial::NotGranted => "tool_not_granted",
            GateDenial::InvalidArgs(_) => "invalid_tool_args",
            GateDenial::AdapterUnavailable(_) => "adapter_unavailable",
            GateDenial::McpFailed(_) => "mcp_failed",
        }
    }
}

/// Outcome of authorizing a proposed tool call.
pub enum Authorization<'a> {
    /// Cleared to run immediately.
    Allowed(&'a GrantedTool),
    /// Must be approved by a human before it can run.
    NeedsApproval(&'a GrantedTool),
}

/// Authorize a proposed call: resolve the grant, validate arguments, and decide
/// whether policy requires human approval. Argument validation failures and
/// ungranted tools are hard denials (the adapter never runs).
pub fn authorize<'a>(
    tools: &'a [GrantedTool],
    tool_id: &str,
    args: &Value,
) -> Result<Authorization<'a>, GateDenial> {
    let tool = tools
        .iter()
        .find(|t| t.id == tool_id)
        .ok_or(GateDenial::NotGranted)?;

    // Validate arguments against the tool's input schema (AC-04: malformed args
    // never invoke the adapter).
    if let Ok(validator) = jsonschema::validator_for(&tool.input_schema) {
        let errors: Vec<String> = validator.iter_errors(args).map(|e| e.to_string()).collect();
        if !errors.is_empty() {
            return Err(GateDenial::InvalidArgs(errors.join("; ")));
        }
    }

    // Protected (write/destructive) operations require approval per policy.
    let protected = matches!(tool.operation.as_str(), "write" | "destructive");
    let policy_requires = match tool.approval.as_str() {
        "always" => true,
        "on_write" => protected,
        "never" => false,
        _ => protected,
    };
    if policy_requires {
        Ok(Authorization::NeedsApproval(tool))
    } else {
        Ok(Authorization::Allowed(tool))
    }
}

/// The local (in-process) tool adapter. Only read tools ship in the runtime
/// slice; HTTP/MCP adapters are feature-flagged for Milestone 3.
pub struct LocalTools;

impl LocalTools {
    pub async fn invoke(&self, tool: &GrantedTool, args: &Value) -> Result<Value, GateDenial> {
        // MCP-backed tools call the attached server by the tool's name.
        if let Some(server) = &tool.mcp_server {
            return crate::runtime::mcp::call_tool(server, &tool.name, args)
                .await
                .map_err(|e| GateDenial::McpFailed(e.message));
        }
        // Otherwise the local adapter; HTTP refs stay unavailable.
        if tool.adapter_ref.is_empty() || tool.adapter_ref.starts_with("local.") {
            Ok(self.invoke_local(&tool.adapter_ref, args))
        } else {
            Err(GateDenial::AdapterUnavailable(tool.adapter_ref.clone()))
        }
    }

    fn invoke_local(&self, adapter_ref: &str, args: &Value) -> Value {
        match adapter_ref {
            "local.read_document" | "" => {
                let id = args
                    .get("documentId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown");
                json!({
                    "documentId": id,
                    "text": document_text(id),
                })
            }
            other => json!({ "adapterRef": other, "note": "no-op local tool", "args": args }),
        }
    }
}

/// A tiny deterministic corpus so read_document returns stable content.
fn document_text(id: &str) -> String {
    match id {
        "doc_123" => "Q3 revenue grew 12% year over year, driven by enterprise renewals.".to_string(),
        _ => format!("Document {id}: sample source text for deterministic local runs."),
    }
}
