//! Resource export / code generation.
//!
//! Turns a stored resource into a portable artifact:
//!   - **skill** → a `SKILL.md` (YAML frontmatter + instructions) or raw JSON.
//!   - **agent** → runnable Python scaffolding for **Google ADK** or
//!     **LangChain**, or raw JSON.
//!
//! Generators resolve the agent's referenced model / tools / skills / MCP
//! servers from the registry (using each resource's current body) to fill in
//! the model string, tool stubs and MCP wiring. Tool bodies are emitted as
//! stubs that raise `NotImplementedError` — the exported project is a faithful
//! skeleton the user completes, not a full port of the harness.

use crate::error::{AppError, AppResult};
use crate::registry;
use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub filename: String,
    pub content: String,
    /// Hint for the UI's syntax/preview: "markdown" | "python" | "json".
    pub language: String,
}

pub async fn export(pool: &SqlitePool, id: &str, format: &str) -> AppResult<ExportResult> {
    let draft = registry::get(pool, id).await?;
    let body = &draft.body;
    let slug = if draft.slug.is_empty() { id.to_string() } else { draft.slug.clone() };
    match (draft.kind.as_str(), format) {
        ("skill", "skill_md") => Ok(skill_markdown(&slug, body)),
        ("skill", "json") | ("agent", "json") => Ok(json_export(&slug, body)),
        ("agent", "google_adk") => Ok(agent_google_adk(pool, &slug, body).await),
        ("agent", "langchain") => Ok(agent_langchain(pool, &slug, body).await),
        (k, f) => Err(AppError::bad_request(format!("cannot export a {k} as '{f}'"))),
    }
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

/// A valid Python identifier derived from an arbitrary name (snake-ish).
fn py_ident(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    let base = if trimmed.is_empty() { "tool".to_string() } else { trimmed.to_lowercase() };
    if base.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(true) {
        format!("_{base}")
    } else {
        base
    }
}

/// Map a JSON-Schema type to a Python type annotation.
fn py_type(t: &str) -> &'static str {
    match t {
        "string" => "str",
        "integer" => "int",
        "number" => "float",
        "boolean" => "bool",
        "array" => "list",
        "object" => "dict",
        _ => "str",
    }
}

/// Function parameters `(name: type, …)` derived from a tool input schema.
fn tool_params(input_schema: &Value) -> String {
    let props = input_schema.get("properties").and_then(|p| p.as_object());
    let Some(props) = props else { return String::new() };
    props
        .iter()
        .map(|(name, spec)| {
            let t = spec.get("type").and_then(|v| v.as_str()).unwrap_or("string");
            format!("{}: {}", py_ident(name), py_type(t))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Triple-double-quoted Python string, with any `"""` neutralised.
fn triple(text: &str) -> String {
    format!("\"\"\"{}\"\"\"", text.replace("\"\"\"", "\\\"\\\"\\\""))
}

/// Resolve a referenced resource's current body (draft or published).
async fn ref_body(pool: &SqlitePool, id: &str) -> Option<Value> {
    registry::get(pool, id).await.ok().map(|d| d.body)
}

/// Gather an agent's referenced tool bodies + attached MCP server bodies, and
/// the always-on skill instructions to fold into the prompt.
struct Resolved {
    tools: Vec<Value>,
    mcp: Vec<Value>,
    skill_instructions: Vec<(String, String)>, // (name, instructions)
}

async fn resolve(pool: &SqlitePool, body: &Value) -> Resolved {
    let mut tools = Vec::new();
    if let Some(arr) = body.get("tools").and_then(|v| v.as_array()) {
        for r in arr {
            if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
                if let Some(b) = ref_body(pool, id).await {
                    tools.push(b);
                }
            }
        }
    }
    let mut mcp = Vec::new();
    if let Some(arr) = body.get("mcpServers").and_then(|v| v.as_array()) {
        for r in arr {
            if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
                if let Some(b) = ref_body(pool, id).await {
                    mcp.push(b);
                }
            }
        }
    }
    let mut skill_instructions = Vec::new();
    if let Some(arr) = body.get("skills").and_then(|v| v.as_array()) {
        for r in arr {
            let activation = r.get("activation").and_then(|v| v.as_str()).unwrap_or("on_demand");
            if activation != "always" {
                continue;
            }
            if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
                if let Some(b) = ref_body(pool, id).await {
                    let name = s(&b, "name").to_string();
                    let ins = s(&b, "instructions").to_string();
                    if !ins.is_empty() {
                        skill_instructions.push((name, ins));
                    }
                }
            }
        }
    }
    Resolved { tools, mcp, skill_instructions }
}

/// Instruction text = agent instructions + any always-on skill instructions.
fn full_instruction(body: &Value, r: &Resolved) -> String {
    let mut out = s(body, "instructions").to_string();
    for (name, ins) in &r.skill_instructions {
        out.push_str(&format!("\n\n## Skill: {name}\n{ins}"));
    }
    out
}

// ---------------------------------------------------------------------------
// Skill → SKILL.md
// ---------------------------------------------------------------------------

fn skill_markdown(slug: &str, body: &Value) -> ExportResult {
    let name = s(body, "name");
    let description = s(body, "description");
    let activation = if s(body, "activation").is_empty() { "on_demand" } else { s(body, "activation") };
    let tags = body
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|t| t.as_str()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();

    let mut out = String::from("---\n");
    out.push_str(&format!("name: {name}\n"));
    if !description.is_empty() {
        out.push_str(&format!("description: {description}\n"));
    }
    out.push_str(&format!("activation: {activation}\n"));
    if !tags.is_empty() {
        out.push_str(&format!("tags: [{tags}]\n"));
    }
    out.push_str("---\n\n");
    out.push_str(s(body, "instructions"));
    if !out.ends_with('\n') {
        out.push('\n');
    }
    ExportResult { filename: format!("{slug}.SKILL.md"), content: out, language: "markdown".into() }
}

fn json_export(slug: &str, body: &Value) -> ExportResult {
    let content = serde_json::to_string_pretty(body).unwrap_or_else(|_| "{}".into());
    ExportResult { filename: format!("{slug}.json"), content, language: "json".into() }
}

// ---------------------------------------------------------------------------
// Agent → Google ADK
// ---------------------------------------------------------------------------

async fn agent_google_adk(pool: &SqlitePool, slug: &str, body: &Value) -> ExportResult {
    let r = resolve(pool, body).await;
    let name = s(body, "name");
    let description = s(body, "description");
    let (provider, model_id) = agent_model(pool, body).await;
    let (model_expr, needs_litellm) = adk_model_expr(&provider, &model_id);

    let mut imports = vec!["from google.adk.agents import Agent".to_string()];
    if needs_litellm {
        imports.push("from google.adk.models.lite_llm import LiteLlm".to_string());
    }
    if !r.mcp.is_empty() {
        imports.push(
            "from google.adk.tools.mcp_tool.mcp_toolset import MCPToolset, StdioServerParameters".to_string(),
        );
    }

    let mut funcs = String::new();
    let mut tool_exprs: Vec<String> = Vec::new();
    for t in &r.tools {
        let fname = py_ident(s(t, "name"));
        let params = tool_params(t.get("inputSchema").unwrap_or(&Value::Null));
        let desc = s(t, "description");
        funcs.push_str(&format!(
            "def {fname}({params}) -> dict:\n    {}\n    raise NotImplementedError(\"Implement this tool (exported from Agent Studio).\")\n\n",
            triple(if desc.is_empty() { "Tool exported from Agent Studio." } else { desc })
        ));
        tool_exprs.push(fname);
    }
    for m in &r.mcp {
        let command = s(m, "command");
        let args = m
            .get("args")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| format!("{x:?}")).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        tool_exprs.push(format!(
            "MCPToolset(connection_params=StdioServerParameters(command={command:?}, args=[{args}]))"
        ));
    }

    let instruction = full_instruction(body, &r);
    let tools_list = tool_exprs.join(",\n        ");
    let content = format!(
        "\"\"\"Generated by Agent Studio — Google ADK agent.\n\
         Docs: https://google.github.io/adk-docs/  ·  run with `adk run` / `adk web`.\n\
         Tool bodies are stubs — implement them where marked.\n\"\"\"\n\
         {imports}\n\n\
         {funcs}root_agent = Agent(\n    \
         name={name_ident:?},\n    \
         model={model_expr},\n    \
         description={description:?},\n    \
         instruction={instruction},\n    \
         tools=[\n        {tools_list}\n    ],\n)\n",
        imports = imports.join("\n"),
        funcs = funcs,
        name_ident = py_ident(name),
        model_expr = model_expr,
        description = description,
        instruction = triple(&instruction),
        tools_list = tools_list,
    );
    ExportResult { filename: format!("{slug}_adk_agent.py"), content, language: "python".into() }
}

/// ADK model expression. Gemini models pass through as a string; anything else
/// is wrapped in LiteLlm so ADK can route it.
fn adk_model_expr(provider: &str, model_id: &str) -> (String, bool) {
    if provider == "gemini" || provider == "google" || model_id.starts_with("gemini") {
        let m = if model_id.is_empty() { "gemini-2.0-flash" } else { model_id };
        (format!("{m:?}"), false)
    } else if provider.is_empty() || provider == "fake" {
        // No real provider configured — leave a sensible default + a hint.
        ("\"gemini-2.0-flash\"  # TODO: set your model".to_string(), false)
    } else {
        let m = if provider == "litellm" || model_id.contains('/') {
            model_id.to_string()
        } else {
            format!("{provider}/{model_id}")
        };
        (format!("LiteLlm(model={m:?})"), true)
    }
}

// ---------------------------------------------------------------------------
// Agent → LangChain
// ---------------------------------------------------------------------------

async fn agent_langchain(pool: &SqlitePool, slug: &str, body: &Value) -> ExportResult {
    let r = resolve(pool, body).await;
    let description = s(body, "description");
    let (provider, model_id) = agent_model(pool, body).await;
    let (model_expr, model_import) = lc_model_expr(&provider, &model_id);

    let mut imports = vec![
        "from langchain_core.tools import tool".to_string(),
        "from langgraph.prebuilt import create_react_agent".to_string(),
        model_import,
    ];
    if !r.mcp.is_empty() {
        imports.push("# MCP: see `langchain-mcp-adapters` to load the servers below as tools.".to_string());
    }

    let mut funcs = String::new();
    let mut tool_names: Vec<String> = Vec::new();
    for t in &r.tools {
        let fname = py_ident(s(t, "name"));
        let params = tool_params(t.get("inputSchema").unwrap_or(&Value::Null));
        let desc = s(t, "description");
        funcs.push_str(&format!(
            "@tool\ndef {fname}({params}) -> str:\n    {}\n    raise NotImplementedError(\"Implement this tool (exported from Agent Studio).\")\n\n",
            triple(if desc.is_empty() { "Tool exported from Agent Studio." } else { desc })
        ));
        tool_names.push(fname);
    }

    let mut mcp_note = String::new();
    for m in &r.mcp {
        mcp_note.push_str(&format!(
            "# MCP server {:?}: command={:?} args={:?}\n",
            s(m, "name"),
            s(m, "command"),
            m.get("args").cloned().unwrap_or(Value::Array(vec![]))
        ));
    }

    let instruction = full_instruction(body, &r);
    let content = format!(
        "\"\"\"Generated by Agent Studio — LangChain / LangGraph agent.\n\
         Docs: https://python.langchain.com/  ·  tool bodies are stubs.\n\"\"\"\n\
         {imports}\n\n\
         {mcp_note}{funcs}llm = {model_expr}\n\n\
         # description: {description}\n\
         agent = create_react_agent(\n    llm,\n    tools=[{names}],\n    prompt={prompt},\n)\n\n\
         if __name__ == \"__main__\":\n    \
         result = agent.invoke({{\"messages\": [(\"user\", \"Hello\")]}})\n    \
         print(result[\"messages\"][-1].content)\n",
        imports = imports.join("\n"),
        mcp_note = mcp_note,
        funcs = funcs,
        model_expr = model_expr,
        description = description,
        names = tool_names.join(", "),
        prompt = triple(&instruction),
    );
    ExportResult { filename: format!("{slug}_langchain_agent.py"), content, language: "python".into() }
}

/// LangChain model expression + the import line it needs.
fn lc_model_expr(provider: &str, model_id: &str) -> (String, String) {
    let init_import = "from langchain.chat_models import init_chat_model".to_string();
    match provider {
        "anthropic" => (format!("init_chat_model(\"anthropic:{model_id}\")"), init_import),
        "openai" => (format!("init_chat_model(\"openai:{model_id}\")"), init_import),
        "gemini" | "google" => (format!("init_chat_model(\"google_genai:{model_id}\")"), init_import),
        "litellm" => (
            format!("ChatLiteLLM(model={model_id:?})"),
            "from langchain_community.chat_models import ChatLiteLLM".to_string(),
        ),
        _ => (
            "init_chat_model(\"openai:gpt-4o\")  # TODO: set your model/provider".to_string(),
            init_import,
        ),
    }
}

/// Resolve the agent's (provider, model_id) from its model profile, or inline.
async fn agent_model(pool: &SqlitePool, body: &Value) -> (String, String) {
    let m = body.get("model").cloned().unwrap_or(Value::Null);
    if let Some(provider) = m.get("provider").and_then(|v| v.as_str()) {
        return (provider.to_string(), s(&m, "modelId").to_string());
    }
    if let Some(pid) = m.get("profileId").and_then(|v| v.as_str()) {
        if !pid.is_empty() {
            if let Some(pb) = ref_body(pool, pid).await {
                return (s(&pb, "provider").to_string(), s(&pb, "modelId").to_string());
            }
        }
    }
    (String::new(), String::new())
}
