//! Canonical data contracts.
//!
//! One set of types backs the editor form, storage, IPC and (later) runtime
//! compilation — the spec's "one canonical AgentDefinition schema" rule. Bodies
//! travel as typed structs where we validate them and as `serde_json::Value`
//! where the UI needs an open-ended editor (input/output JSON Schemas).
//!
//! Field names serialize to camelCase to match the spec's illustrative JSON and
//! the TypeScript contracts shared with the frontend. The internal schema
//! dialect for input/output is JSON Schema 2020-12 (see `schema` module).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Kinds of independently versioned resources in the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceKind {
    Agent,
    Skill,
    Tool,
    Mcp,
    Model,
    Workflow,
    Evaluator,
    Knowledge,
}

impl ResourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ResourceKind::Agent => "agent",
            ResourceKind::Skill => "skill",
            ResourceKind::Tool => "tool",
            ResourceKind::Mcp => "mcp",
            ResourceKind::Model => "model",
            ResourceKind::Workflow => "workflow",
            ResourceKind::Evaluator => "evaluator",
            ResourceKind::Knowledge => "knowledge",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "agent" => ResourceKind::Agent,
            "skill" => ResourceKind::Skill,
            "tool" => ResourceKind::Tool,
            "mcp" => ResourceKind::Mcp,
            "model" => ResourceKind::Model,
            "workflow" => ResourceKind::Workflow,
            "evaluator" => ResourceKind::Evaluator,
            "knowledge" => ResourceKind::Knowledge,
            _ => return None,
        })
    }
}

/// Lifecycle status of a resource identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceStatus {
    Draft,
    Published,
    Archived,
}

impl ResourceStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ResourceStatus::Draft => "draft",
            ResourceStatus::Published => "published",
            ResourceStatus::Archived => "archived",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "published" => ResourceStatus::Published,
            "archived" => ResourceStatus::Archived,
            _ => ResourceStatus::Draft,
        }
    }
}

/// A pinned reference to another resource at an exact version.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionRef {
    pub id: String,
    pub version: String,
}

// ---------------------------------------------------------------------------
// Agent definition (page 12 of the spec)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    Single,
    Adaptive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillActivation {
    Always,
    OnDemand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolApproval {
    Never,
    Always,
    OnWrite,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentModelRef {
    pub profile_id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSkillRef {
    pub id: String,
    pub version: String,
    pub activation: SkillActivation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolRef {
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub approval: ToolApproval,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// An attached local MCP server. Its tools are discovered at run time and made
/// available to the agent. `approval` governs those tools (default `never`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMcpRef {
    pub id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub approval: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentContext {
    #[serde(default)]
    pub sources: Vec<VersionRef>,
    #[serde(default = "default_max_retrieved")]
    pub max_retrieved_chunks: u32,
}

fn default_max_retrieved() -> u32 {
    6
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMemory {
    #[serde(default = "default_true")]
    pub working: bool,
    #[serde(default)]
    pub persistent: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    Structured,
    Text,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentExecution {
    pub mode: AgentMode,
    #[serde(default = "default_max_turns")]
    pub max_turns: u32,
    #[serde(default = "default_max_tool_calls")]
    pub max_tool_calls: u32,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_input_tokens")]
    pub max_input_tokens: u32,
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: u32,
    #[serde(default)]
    pub streaming: bool,
}

fn default_max_turns() -> u32 {
    8
}
fn default_max_tool_calls() -> u32 {
    12
}
fn default_max_retries() -> u32 {
    2
}
fn default_timeout_ms() -> u64 {
    120_000
}
fn default_max_input_tokens() -> u32 {
    16_000
}
fn default_max_output_tokens() -> u32 {
    2_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEffects {
    ApprovalRequired,
    Allowed,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPolicy {
    #[serde(default)]
    pub network_allowlist: Vec<String>,
    #[serde(default)]
    pub filesystem_roots: Vec<String>,
    pub side_effects: SideEffects,
    #[serde(default)]
    pub secret_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentEvaluatorRef {
    pub id: String,
    pub version: String,
    #[serde(default = "default_true")]
    pub blocking: bool,
}

/// The canonical agent manifest. This is the exact shape stored in draft bodies
/// and published snapshots and compiled by the runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDefinition {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub description: String,
    pub objective: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub icon: Option<String>,
    pub model: AgentModelRef,
    pub instructions: String,
    #[serde(default)]
    pub skills: Vec<AgentSkillRef>,
    #[serde(default)]
    pub tools: Vec<AgentToolRef>,
    #[serde(default)]
    pub mcp_servers: Vec<AgentMcpRef>,
    pub context: AgentContext,
    pub memory: AgentMemory,
    pub input_schema: Value,
    pub output_schema: Value,
    #[serde(default = "default_output_mode")]
    pub output_mode: OutputMode,
    pub execution: AgentExecution,
    pub policy: AgentPolicy,
    #[serde(default)]
    pub evaluators: Vec<AgentEvaluatorRef>,
    #[serde(default = "default_retention")]
    pub retention_days: u32,
}

fn default_schema_version() -> u32 {
    1
}
fn default_retention() -> u32 {
    30
}
fn default_output_mode() -> OutputMode {
    OutputMode::Structured
}

// ---------------------------------------------------------------------------
// Skill (pages 6 & 13)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillResource {
    pub artifact_id: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDefinition {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub description: String,
    /// SKILL.md markdown body.
    pub instructions: String,
    pub activation: SkillActivation,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<VersionRef>,
    #[serde(default)]
    pub required_tools: Vec<String>,
    #[serde(default)]
    pub resources: Vec<SkillResource>,
}

// ---------------------------------------------------------------------------
// Tool (page 7 & 13)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolAdapter {
    Local,
    Http,
    Mcp,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolOperation {
    Read,
    Write,
    Destructive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub description: String,
    pub input_schema: Value,
    #[serde(default)]
    pub output_schema: Option<Value>,
    pub adapter: ToolAdapter,
    /// Identifier of the backing adapter/MCP server (secrets resolved by harness).
    #[serde(default)]
    pub adapter_ref: String,
    pub operation: ToolOperation,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default = "default_tool_timeout")]
    pub timeout_ms: u64,
    #[serde(default)]
    pub idempotent: bool,
}

fn default_tool_timeout() -> u64 {
    30_000
}

// ---------------------------------------------------------------------------
// Model profile (page 7 & 13)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCapabilities {
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub structured_output: bool,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub reasoning: bool,
}

/// Full set of LiteLLM / OpenAI-compatible completion parameters that can be
/// pinned on a model profile and threaded into every request. All optional; a
/// provider adapter emits only the ones it supports (and merges `extra_params`
/// for anything not modeled here). Field names mirror the LiteLLM/OpenAI wire
/// keys in camelCase.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    /// `"text"` | `"json_object"` | `"json_schema"`. `None` keeps the harness
    /// default (JSON object, since structured output is schema-validated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_format: Option<String>,
    /// `"low"` | `"medium"` | `"high"` for reasoning models.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_headers: BTreeMap<String, String>,
    /// Arbitrary pass-through keys merged verbatim into the request body.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub extra_params: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub description: String,
    /// Provider adapter key, e.g. "fake", "anthropic", "litellm".
    pub provider: String,
    /// Provider model identifier, e.g. "claude-opus-4-8" or a LiteLLM model
    /// string like "anthropic/claude-opus-4-8".
    pub model_id: String,
    #[serde(default)]
    pub endpoint_ref: Option<String>,
    #[serde(default)]
    pub credential_ref: Option<String>,
    /// Base URL for OpenAI-compatible providers (`openai`, `litellm`). For
    /// `litellm` this points at a LiteLLM proxy/gateway (default
    /// http://localhost:4000); for `openai` it overrides the default endpoint.
    #[serde(default)]
    pub api_base: Option<String>,
    pub capabilities: ModelCapabilities,
    #[serde(default = "default_context_limit")]
    pub context_limit: u32,
    /// Deprecated in favor of `params.temperature`; still read as a fallback.
    #[serde(default)]
    pub default_temperature: Option<f64>,
    #[serde(default)]
    pub params: ModelParams,
}

fn default_context_limit() -> u32 {
    200_000
}

impl ModelParams {
    /// Parse completion params from a model-profile body (`body.params`),
    /// falling back to legacy top-level `defaultTemperature`. Tolerant: a
    /// malformed `params` yields defaults.
    pub fn from_body(body: &Value) -> Self {
        let mut params: ModelParams = body
            .get("params")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        if params.temperature.is_none() {
            params.temperature = body.get("defaultTemperature").and_then(|v| v.as_f64());
        }
        params
    }

    /// Apply an agent-level temperature override (wins over the profile value).
    pub fn with_temperature_override(mut self, temperature: Option<f64>) -> Self {
        if let Some(t) = temperature {
            self.temperature = Some(t);
        }
        self
    }
}
