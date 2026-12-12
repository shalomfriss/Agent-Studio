//! Per-kind semantic validation.
//!
//! Validation is shape + semantics on top of serde parsing. It returns a flat
//! list of issues (errors block publish; warnings are advisory), each tagged
//! with a field path the editor renders beside the matching control.

use crate::contracts::*;
use crate::schema;
use crate::error::FieldErrors;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub path: String,
    pub message: String,
    pub severity: Severity,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationResult {
    pub ok: bool,
    pub issues: Vec<Issue>,
}

impl ValidationResult {
    pub fn has_errors(&self) -> bool {
        self.issues.iter().any(|i| i.severity == Severity::Error)
    }
}

struct Collector {
    issues: Vec<Issue>,
}

impl Collector {
    fn new() -> Self {
        Self { issues: Vec::new() }
    }
    fn error(&mut self, path: &str, msg: impl Into<String>) {
        self.issues.push(Issue {
            path: path.to_string(),
            message: msg.into(),
            severity: Severity::Error,
        });
    }
    fn warn(&mut self, path: &str, msg: impl Into<String>) {
        self.issues.push(Issue {
            path: path.to_string(),
            message: msg.into(),
            severity: Severity::Warning,
        });
    }
    fn finish(self) -> ValidationResult {
        let ok = !self.issues.iter().any(|i| i.severity == Severity::Error);
        ValidationResult {
            ok,
            issues: self.issues,
        }
    }
}

/// Validate a draft body for the given kind. A failure to deserialize into the
/// typed contract is itself reported as a structural error.
pub fn validate(kind: ResourceKind, body: &Value) -> ValidationResult {
    match kind {
        ResourceKind::Agent => validate_agent(body),
        ResourceKind::Skill => validate_skill(body),
        ResourceKind::Tool => validate_tool(body),
        ResourceKind::Model => validate_model(body),
        ResourceKind::Evaluator => validate_evaluator(body),
        ResourceKind::Workflow => crate::workflow::validate(body),
        ResourceKind::Knowledge => validate_knowledge(body),
        ResourceKind::Mcp => validate_mcp(body),
    }
}

fn validate_mcp(body: &Value) -> ValidationResult {
    let mut c = Collector::new();
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
    require_nonempty(&mut c, "/name", name, "Name");

    let transport = body.get("transport").and_then(|v| v.as_str()).unwrap_or("");
    match transport {
        "stdio" => {
            let command = body.get("command").and_then(|v| v.as_str()).unwrap_or("");
            require_nonempty(&mut c, "/command", command, "Command");
        }
        "http" | "sse" => {
            let url = body.get("url").and_then(|v| v.as_str()).unwrap_or("");
            require_nonempty(&mut c, "/url", url, "Server URL");
        }
        _ => c.error("/transport", "transport must be one of: stdio, http, sse"),
    }
    c.finish()
}

fn validate_knowledge(body: &Value) -> ValidationResult {
    let mut c = Collector::new();
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
    require_nonempty(&mut c, "/name", name, "Name");
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    if content.trim().is_empty() {
        c.warn("/content", "knowledge source has no content yet");
    }
    c.finish()
}

fn validate_evaluator(body: &Value) -> ValidationResult {
    let mut c = Collector::new();
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
    require_nonempty(&mut c, "/name", name, "Name");

    let ty = body.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if !matches!(ty, "schema" | "rule" | "model_judge") {
        c.error("/type", "type must be one of: schema, rule, model_judge");
    }

    match ty {
        "schema" => {
            let mut fe = FieldErrors::new();
            if let Some(schema) = body.pointer("/config/schema") {
                schema::check_is_schema(schema, "/config/schema", &mut fe);
            } else {
                c.error("/config/schema", "schema evaluator requires config.schema");
            }
            for f in fe.into_vec() {
                c.error(&f.path, f.message);
            }
        }
        "rule" => {
            if body.pointer("/config/checks").and_then(|v| v.as_array()).is_none() {
                c.error("/config/checks", "rule evaluator requires config.checks array");
            }
        }
        "model_judge" => {
            let t = body.get("threshold").and_then(|v| v.as_f64()).unwrap_or(0.5);
            if !(0.0..=1.0).contains(&t) {
                c.error("/threshold", "threshold must be between 0 and 1");
            }
        }
        _ => {}
    }
    c.finish()
}

fn require_nonempty(c: &mut Collector, path: &str, value: &str, label: &str) {
    if value.trim().is_empty() {
        c.error(path, format!("{label} is required"));
    }
}

fn validate_agent(body: &Value) -> ValidationResult {
    let mut c = Collector::new();
    let agent: AgentDefinition = match serde_json::from_value(body.clone()) {
        Ok(a) => a,
        Err(e) => {
            c.error("/", format!("malformed agent definition: {e}"));
            return c.finish();
        }
    };

    require_nonempty(&mut c, "/name", &agent.name, "Name");
    require_nonempty(&mut c, "/objective", &agent.objective, "Objective");
    require_nonempty(&mut c, "/instructions", &agent.instructions, "Instructions");
    require_nonempty(&mut c, "/model/profileId", &agent.model.profile_id, "Model profile");

    // input/output schemas must be valid JSON Schema (contracts are required).
    let mut fe = FieldErrors::new();
    schema::check_is_schema(&agent.input_schema, "/inputSchema", &mut fe);
    schema::check_is_schema(&agent.output_schema, "/outputSchema", &mut fe);
    for f in fe.into_vec() {
        c.error(&f.path, f.message);
    }

    // Execution limits sanity.
    if agent.execution.max_turns == 0 {
        c.error("/execution/maxTurns", "must be at least 1");
    }
    if agent.execution.timeout_ms == 0 {
        c.error("/execution/timeoutMs", "must be greater than 0");
    }

    // Warn on instruction variables not declared in the input schema.
    for var in template_variables(&agent.instructions) {
        if !schema_has_property(&agent.input_schema, &var) {
            c.warn(
                "/instructions",
                format!("template variable '{{{{{var}}}}}' is not declared in inputSchema"),
            );
        }
    }

    // Structured output requires a non-trivial output schema.
    if matches!(agent.output_mode, OutputMode::Structured) {
        if schema_is_empty_object(&agent.output_schema) {
            c.warn(
                "/outputSchema",
                "structured output selected but outputSchema has no properties",
            );
        }
    }

    c.finish()
}

fn validate_skill(body: &Value) -> ValidationResult {
    let mut c = Collector::new();
    let skill: SkillDefinition = match serde_json::from_value(body.clone()) {
        Ok(s) => s,
        Err(e) => {
            c.error("/", format!("malformed skill definition: {e}"));
            return c.finish();
        }
    };
    require_nonempty(&mut c, "/name", &skill.name, "Name");
    require_nonempty(&mut c, "/instructions", &skill.instructions, "Instructions (SKILL.md)");
    c.finish()
}

fn validate_tool(body: &Value) -> ValidationResult {
    let mut c = Collector::new();
    let tool: ToolDefinition = match serde_json::from_value(body.clone()) {
        Ok(t) => t,
        Err(e) => {
            c.error("/", format!("malformed tool definition: {e}"));
            return c.finish();
        }
    };
    require_nonempty(&mut c, "/name", &tool.name, "Name");

    let mut fe = FieldErrors::new();
    schema::check_is_schema(&tool.input_schema, "/inputSchema", &mut fe);
    if let Some(out) = &tool.output_schema {
        schema::check_is_schema(out, "/outputSchema", &mut fe);
    }
    for f in fe.into_vec() {
        c.error(&f.path, f.message);
    }

    // Destructive/write tools should not silently be idempotent-safe.
    if matches!(tool.operation, ToolOperation::Destructive) && tool.idempotent {
        c.warn(
            "/idempotent",
            "destructive tools are rarely idempotent; confirm retry safety",
        );
    }
    c.finish()
}

fn validate_model(body: &Value) -> ValidationResult {
    let mut c = Collector::new();
    let model: ModelProfile = match serde_json::from_value(body.clone()) {
        Ok(m) => m,
        Err(e) => {
            c.error("/", format!("malformed model profile: {e}"));
            return c.finish();
        }
    };
    require_nonempty(&mut c, "/name", &model.name, "Name");
    require_nonempty(&mut c, "/provider", &model.provider, "Provider");

    // Local CLI providers use their own default model, so an explicit model id is
    // optional for them; API/fake providers must name a model.
    let is_cli = matches!(model.provider.as_str(), "claude-cli" | "codex-cli");
    if !is_cli {
        require_nonempty(&mut c, "/modelId", &model.model_id, "Model identifier");
    }

    // API providers need a credential reference; the fake adapter and local CLI
    // providers (which use their own login) do not.
    // API providers need a credential reference; the fake adapter and local CLI
    // providers (which use their own login) do not. LiteLLM gateways MAY be
    // keyless (a local proxy), so a missing credential is not flagged there.
    let needs_credential = matches!(model.provider.as_str(), "anthropic" | "openai");
    if needs_credential && model.credential_ref.as_deref().unwrap_or("").is_empty() {
        c.warn(
            "/credentialRef",
            "API providers need a credential reference (keychain secret name)",
        );
    }

    // Range-check the pinned completion params so bad values surface pre-publish.
    validate_params(&mut c, &model.params);
    c.finish()
}

/// Range-check the LiteLLM/OpenAI completion params against documented limits.
fn validate_params(c: &mut Collector, p: &ModelParams) {
    if let Some(t) = p.temperature {
        if !(0.0..=2.0).contains(&t) {
            c.error("/params/temperature", "temperature must be between 0 and 2");
        }
    }
    if let Some(v) = p.top_p {
        if !(0.0..=1.0).contains(&v) {
            c.error("/params/topP", "topP must be between 0 and 1");
        }
    }
    if let Some(v) = p.frequency_penalty {
        if !(-2.0..=2.0).contains(&v) {
            c.error("/params/frequencyPenalty", "frequencyPenalty must be between -2 and 2");
        }
    }
    if let Some(v) = p.presence_penalty {
        if !(-2.0..=2.0).contains(&v) {
            c.error("/params/presencePenalty", "presencePenalty must be between -2 and 2");
        }
    }
    if let Some(0) = p.max_tokens {
        c.error("/params/maxTokens", "maxTokens must be greater than 0 (leave blank for the provider default)");
    }
    if let Some(ref r) = p.response_format {
        if !matches!(r.as_str(), "text" | "json_object" | "json_schema") {
            c.error("/params/responseFormat", "responseFormat must be text, json_object, or json_schema");
        }
    }
    if let Some(ref e) = p.reasoning_effort {
        if !matches!(e.as_str(), "low" | "medium" | "high") {
            c.error("/params/reasoningEffort", "reasoningEffort must be low, medium, or high");
        }
    }
}

// --- small helpers -------------------------------------------------------

/// Extract `{{var}}` tokens from instruction text.
fn template_variables(text: &str) -> Vec<String> {
    let mut vars = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'{' && bytes[i + 1] == b'{' {
            if let Some(end) = text[i + 2..].find("}}") {
                let name = text[i + 2..i + 2 + end].trim().to_string();
                if !name.is_empty() && !vars.contains(&name) {
                    vars.push(name);
                }
                i = i + 2 + end + 2;
                continue;
            }
        }
        i += 1;
    }
    vars
}

fn schema_has_property(schema: &Value, prop: &str) -> bool {
    schema
        .get("properties")
        .and_then(|p| p.get(prop))
        .is_some()
}

fn schema_is_empty_object(schema: &Value) -> bool {
    match schema.get("properties") {
        Some(Value::Object(m)) => m.is_empty(),
        _ => true,
    }
}
