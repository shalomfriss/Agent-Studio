//! Model provider adapters behind the `next_action` port.
//!
//! `fake` (deterministic, default, fully tested) plus real `anthropic` and
//! `openai` adapters, selected by the model profile's provider. Real providers
//! are credential-gated and never required for CI. The wire-format mapping
//! (conversation → request, response → decision) is implemented as pure
//! functions with unit tests; only the HTTP round-trip itself is unverified in
//! this environment.

use crate::error::{AppError, AppResult};
use crate::runtime::conversation::{Conversation, PendingToolCall, Turn};
use crate::runtime::model::{FakeModel, GrantedTool, ModelDecision, TurnUsage};
use crate::secrets;
use serde_json::{json, Value};

/// Model identity resolved from the agent's pinned model profile.
#[derive(Debug, Clone)]
pub struct ResolvedModel {
    pub provider: String,
    pub model_id: String,
    pub credential_ref: Option<String>,
    pub temperature: Option<f64>,
}

impl Default for ResolvedModel {
    fn default() -> Self {
        ResolvedModel { provider: "fake".into(), model_id: "fake-structured".into(), credential_ref: None, temperature: None }
    }
}

const DEFAULT_MAX_TOKENS: u32 = 2048;

/// Dispatch one turn to the configured provider.
pub async fn decide(
    model: &ResolvedModel,
    conv: &Conversation,
    tools: &[GrantedTool],
    output_schema: &Value,
    max_output_tokens: u32,
) -> AppResult<ModelDecision> {
    match model.provider.as_str() {
        "anthropic" => anthropic(model, conv, tools, output_schema, max_output_tokens).await,
        "openai" => openai(model, conv, tools, output_schema, max_output_tokens).await,
        "claude-cli" => cli(cli_binary(&model.provider), model, conv, tools, output_schema).await,
        "codex-cli" => cli(cli_binary(&model.provider), model, conv, tools, output_schema).await,
        "fake" => Ok(FakeModel.next_action(conv, tools, output_schema).await),
        other => Err(AppError::bad_request(format!(
            "unknown model provider '{other}' — no adapter is registered"
        ))),
    }
}

/// The local CLI binary that backs a CLI provider.
pub fn cli_binary(provider: &str) -> &'static str {
    match provider {
        "claude-cli" => "claude",
        "codex-cli" => "codex",
        _ => "",
    }
}

/// A model id to pass to a local CLI, or None to use the CLI's own default.
/// Filters out empty and offline/placeholder ids (e.g. a profile cloned from the
/// fake adapter) that the CLI would reject.
pub fn cli_model_id(model_id: &str) -> Option<&str> {
    let m = model_id.trim();
    if m.is_empty() || m.starts_with("fake") {
        None
    } else {
        Some(m)
    }
}

/// True when `name` is an executable found on PATH (fast, no subprocess).
pub fn binary_available(name: &str) -> bool {
    let Ok(path) = std::env::var("PATH") else { return false };
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(name);
        candidate.is_file()
    })
}

fn api_key(model: &ResolvedModel, provider: &str) -> AppResult<String> {
    let name = model
        .credential_ref
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::bad_request(format!("{provider} model profile has no credentialRef — set one in Settings → Secrets")))?;
    secrets::get_secret_value(name)
        .ok_or_else(|| AppError::bad_request(format!("secret '{name}' is not set in the keychain")))
}

// ---------------------------------------------------------------------------
// Anthropic (Messages API)
// ---------------------------------------------------------------------------

async fn anthropic(
    model: &ResolvedModel,
    conv: &Conversation,
    tools: &[GrantedTool],
    output_schema: &Value,
    max_output_tokens: u32,
) -> AppResult<ModelDecision> {
    let key = api_key(model, "anthropic")?;
    let body = build_anthropic_request(model, conv, tools, output_schema, max_output_tokens);
    let resp = reqwest::Client::new()
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| AppError::internal(format!("anthropic request failed: {e}")))?;
    let payload = check_json(resp, "anthropic").await?;
    parse_anthropic_response(&payload)
}

pub fn build_anthropic_request(
    model: &ResolvedModel,
    conv: &Conversation,
    tools: &[GrantedTool],
    output_schema: &Value,
    max_output_tokens: u32,
) -> Value {
    let system = format!(
        "{}\n\nWhen you produce the FINAL answer, return ONLY a JSON object that validates against this JSON Schema:\n{}",
        conv.instructions, output_schema
    );

    let mut messages = vec![json!({ "role": "user", "content": format!("Input:\n{}", conv.input) })];
    for turn in &conv.turns {
        match turn {
            Turn::Assistant { text, calls } => {
                let mut content = Vec::new();
                if let Some(t) = text {
                    if !t.is_empty() {
                        content.push(json!({ "type": "text", "text": t }));
                    }
                }
                for c in calls {
                    content.push(json!({ "type": "tool_use", "id": c.id, "name": c.tool_id, "input": c.args }));
                }
                messages.push(json!({ "role": "assistant", "content": content }));
            }
            Turn::ToolResults(results) => {
                let content: Vec<Value> = results
                    .iter()
                    .map(|r| json!({ "type": "tool_result", "tool_use_id": r.id, "content": r.content.to_string(), "is_error": r.is_error }))
                    .collect();
                messages.push(json!({ "role": "user", "content": content }));
            }
            Turn::RepairFeedback(f) => {
                messages.push(json!({ "role": "user", "content": format!("Your previous answer was invalid: {f}. Return a corrected JSON object.") }));
            }
        }
    }

    let mut req = json!({
        "model": model.model_id,
        "max_tokens": if max_output_tokens == 0 { DEFAULT_MAX_TOKENS } else { max_output_tokens },
        "system": system,
        "messages": messages,
    });
    if let Some(t) = model.temperature {
        req["temperature"] = json!(t);
    }
    if !tools.is_empty() {
        req["tools"] = Value::Array(
            tools
                .iter()
                .map(|t| json!({ "name": t.id, "description": t.description, "input_schema": t.input_schema }))
                .collect(),
        );
    }
    req
}

pub fn parse_anthropic_response(payload: &Value) -> AppResult<ModelDecision> {
    let usage = TurnUsage {
        input_tokens: payload.pointer("/usage/input_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        output_tokens: payload.pointer("/usage/output_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
    };
    let content = payload.get("content").and_then(|c| c.as_array()).cloned().unwrap_or_default();

    let mut text = String::new();
    let mut calls = Vec::new();
    for block in &content {
        match block.get("type").and_then(|t| t.as_str()) {
            Some("text") => text.push_str(block.get("text").and_then(|t| t.as_str()).unwrap_or("")),
            Some("tool_use") => calls.push(PendingToolCall {
                id: block.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                tool_id: block.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                args: block.get("input").cloned().unwrap_or(json!({})),
            }),
            _ => {}
        }
    }

    if !calls.is_empty() {
        let t = if text.is_empty() { None } else { Some(text) };
        Ok(ModelDecision::ToolCalls { text: t, calls, usage })
    } else {
        let output = extract_json(&text).unwrap_or_else(|| json!({ "text": text }));
        Ok(ModelDecision::Final { output, text: "Model response".into(), usage })
    }
}

// ---------------------------------------------------------------------------
// OpenAI (Chat Completions)
// ---------------------------------------------------------------------------

async fn openai(
    model: &ResolvedModel,
    conv: &Conversation,
    tools: &[GrantedTool],
    output_schema: &Value,
    _max_output_tokens: u32,
) -> AppResult<ModelDecision> {
    let key = api_key(model, "openai")?;
    let body = build_openai_request(model, conv, tools, output_schema);
    let resp = reqwest::Client::new()
        .post("https://api.openai.com/v1/chat/completions")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| AppError::internal(format!("openai request failed: {e}")))?;
    let payload = check_json(resp, "openai").await?;
    parse_openai_response(&payload)
}

pub fn build_openai_request(
    model: &ResolvedModel,
    conv: &Conversation,
    tools: &[GrantedTool],
    output_schema: &Value,
) -> Value {
    let system = format!(
        "{}\n\nWhen you produce the FINAL answer, respond with a JSON object that matches this JSON Schema:\n{}",
        conv.instructions, output_schema
    );
    let mut messages = vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": format!("Input:\n{}", conv.input) }),
    ];
    for turn in &conv.turns {
        match turn {
            Turn::Assistant { text, calls } => {
                let mut msg = json!({ "role": "assistant", "content": text.clone().unwrap_or_default() });
                if !calls.is_empty() {
                    msg["tool_calls"] = Value::Array(
                        calls
                            .iter()
                            .map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.tool_id, "arguments": c.args.to_string() } }))
                            .collect(),
                    );
                }
                messages.push(msg);
            }
            Turn::ToolResults(results) => {
                for r in results {
                    messages.push(json!({ "role": "tool", "tool_call_id": r.id, "content": r.content.to_string() }));
                }
            }
            Turn::RepairFeedback(f) => {
                messages.push(json!({ "role": "user", "content": format!("Your previous answer was invalid: {f}. Return a corrected JSON object.") }));
            }
        }
    }

    let mut req = json!({
        "model": model.model_id,
        "messages": messages,
        "response_format": { "type": "json_object" },
    });
    if let Some(t) = model.temperature {
        req["temperature"] = json!(t);
    }
    if !tools.is_empty() {
        req["tools"] = Value::Array(
            tools
                .iter()
                .map(|t| json!({ "type": "function", "function": { "name": t.id, "description": t.description, "parameters": t.input_schema } }))
                .collect(),
        );
    }
    req
}

pub fn parse_openai_response(payload: &Value) -> AppResult<ModelDecision> {
    let usage = TurnUsage {
        input_tokens: payload.pointer("/usage/prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        output_tokens: payload.pointer("/usage/completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
    };
    let message = payload.pointer("/choices/0/message").cloned().unwrap_or(json!({}));

    if let Some(tool_calls) = message.get("tool_calls").and_then(|v| v.as_array()) {
        if !tool_calls.is_empty() {
            let calls = tool_calls
                .iter()
                .map(|c| PendingToolCall {
                    id: c.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    tool_id: c.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    args: c
                        .pointer("/function/arguments")
                        .and_then(|v| v.as_str())
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or(json!({})),
                })
                .collect();
            let text = message.get("content").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
            return Ok(ModelDecision::ToolCalls { text, calls, usage });
        }
    }

    let content = message.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let output = serde_json::from_str(content).ok().or_else(|| extract_json(content)).unwrap_or_else(|| json!({ "text": content }));
    Ok(ModelDecision::Final { output, text: "Model response".into(), usage })
}

// ---------------------------------------------------------------------------
// Local CLI providers (claude / codex) — no API key; they use their own login.
// ---------------------------------------------------------------------------

async fn cli(
    binary: &str,
    model: &ResolvedModel,
    conv: &Conversation,
    tools: &[GrantedTool],
    output_schema: &Value,
) -> AppResult<ModelDecision> {
    if binary.is_empty() {
        return Err(AppError::bad_request("no CLI is mapped for this provider"));
    }
    // The CLIs run their own agentic tools; we don't thread harness tools into
    // them. Fail clearly rather than silently ignore a granted tool.
    if !tools.is_empty() {
        return Err(AppError::bad_request(format!(
            "the {binary} CLI provider doesn't support harness tool-calling — use it for tool-free agents, or an API provider for tools"
        )));
    }

    let prompt = build_cli_prompt(conv, output_schema);
    let out = run_cli(binary, &model.model_id, &prompt).await?;
    let output = extract_json(&out).unwrap_or_else(|| json!({ "text": out.trim() }));
    Ok(ModelDecision::Final {
        output,
        text: "CLI response".into(),
        usage: TurnUsage { input_tokens: (prompt.len() / 4) as u32, output_tokens: (out.len() / 4) as u32 },
    })
}

/// Flatten the conversation into a single prompt for a one-shot CLI call.
pub fn build_cli_prompt(conv: &Conversation, output_schema: &Value) -> String {
    let mut p = String::new();
    if !conv.instructions.is_empty() {
        p.push_str(&conv.instructions);
        p.push_str("\n\n");
    }
    p.push_str(&format!("Input:\n{}\n\n", conv.input));
    for turn in &conv.turns {
        if let Turn::RepairFeedback(f) = turn {
            p.push_str(&format!("Your previous answer was invalid: {f}\n\n"));
        }
    }
    p.push_str(&format!(
        "Return ONLY a JSON object (no prose, no code fences) that validates against this JSON Schema:\n{output_schema}"
    ));
    p
}

/// Run a local CLI with the prompt as a trailing argument (the documented
/// non-interactive form: `claude -p "<prompt>"`, `codex exec "<prompt>"`), in a
/// neutral working directory so it cannot touch the user's project files.
/// Times out after 120s.
async fn run_cli(binary: &str, model_id: &str, prompt: &str) -> AppResult<String> {
    use tokio::process::Command;

    if !binary_available(binary) {
        return Err(AppError::bad_request(format!(
            "the '{binary}' CLI was not found on PATH — install it and sign in first"
        )));
    }

    let mut cmd = Command::new(binary);
    // Codex writes its final message to a temp file so we read a clean result
    // instead of scraping its noisy stdout (headers, hook logs, token counts).
    let mut last_message_file: Option<std::path::PathBuf> = None;

    // Only forward a model id the CLI could actually accept. A leftover fake /
    // placeholder id (e.g. a profile cloned from the offline adapter) must NOT be
    // passed — the CLI would reject it; let it use its own default instead.
    let cli_model = cli_model_id(model_id);

    match binary {
        "claude" => {
            // `--print` emits only the final assistant text on stdout.
            cmd.arg("--print");
            if let Some(m) = cli_model {
                cmd.args(["--model", m]);
            }
            cmd.arg(prompt);
        }
        "codex" => {
            // `exec` is non-interactive. `--skip-git-repo-check` lets it run from
            // our neutral working directory (otherwise it refuses outside a
            // trusted git repo). `-o <file>` captures just the final message.
            let out_path = std::env::temp_dir().join(format!("{}.txt", crate::util::new_id("codexout")));
            cmd.arg("exec")
                .arg("--skip-git-repo-check")
                .arg("-o")
                .arg(&out_path);
            if let Some(m) = cli_model {
                cmd.args(["--model", m]);
            }
            cmd.arg(prompt);
            last_message_file = Some(out_path);
        }
        _ => return Err(AppError::bad_request(format!("unsupported CLI '{binary}'"))),
    }
    cmd.current_dir(std::env::temp_dir());
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let child = cmd
        .spawn()
        .map_err(|e| AppError::internal(format!("could not start '{binary}': {e}")))?;

    let output = tokio::time::timeout(std::time::Duration::from_secs(180), child.wait_with_output())
        .await
        .map_err(|_| AppError::internal(format!("'{binary}' timed out after 180s")))?
        .map_err(|e| AppError::internal(format!("'{binary}' failed: {e}")))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        if let Some(p) = &last_message_file {
            let _ = std::fs::remove_file(p);
        }
        return Err(AppError::internal(format!(
            "'{binary}' exited with {}: {}",
            output.status,
            truncate(err.trim(), 400)
        )));
    }

    // Prefer the dedicated last-message file (codex); fall back to stdout.
    if let Some(p) = last_message_file {
        if let Ok(text) = std::fs::read_to_string(&p) {
            let _ = std::fs::remove_file(&p);
            if !text.trim().is_empty() {
                return Ok(text);
            }
        }
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Minimal round-trip used by the "Test connection" command. API providers do a
/// tiny credential-gated call; CLI providers run a one-word generation.
pub async fn test_connection(model: &ResolvedModel) -> AppResult<String> {
    match model.provider.as_str() {
        "fake" => Ok("fake provider needs no credentials".into()),
        "claude-cli" | "codex-cli" => {
            let binary = cli_binary(&model.provider);
            if !binary_available(binary) {
                return Err(AppError::bad_request(format!("'{binary}' CLI not found on PATH — install it and sign in")));
            }
            let out = run_cli(binary, &model.model_id, "Reply with only the word: ready").await?;
            let line = out.trim().lines().next().unwrap_or("").trim();
            Ok(format!("{binary} CLI responded: {}", truncate(line, 80)))
        }
        "anthropic" => {
            let key = api_key(model, "anthropic")?;
            let body = json!({ "model": model.model_id, "max_tokens": 1, "messages": [{ "role": "user", "content": "ping" }] });
            let resp = reqwest::Client::new()
                .post("https://api.anthropic.com/v1/messages")
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
                .json(&body)
                .send()
                .await
                .map_err(|e| AppError::internal(format!("anthropic request failed: {e}")))?;
            check_json(resp, "anthropic").await?;
            Ok("Anthropic connection OK".into())
        }
        "openai" => {
            let key = api_key(model, "openai")?;
            let body = json!({ "model": model.model_id, "max_tokens": 1, "messages": [{ "role": "user", "content": "ping" }] });
            let resp = reqwest::Client::new()
                .post("https://api.openai.com/v1/chat/completions")
                .header("authorization", format!("Bearer {key}"))
                .json(&body)
                .send()
                .await
                .map_err(|e| AppError::internal(format!("openai request failed: {e}")))?;
            check_json(resp, "openai").await?;
            Ok("OpenAI connection OK".into())
        }
        other => Err(AppError::bad_request(format!("no adapter for provider '{other}'"))),
    }
}

async fn check_json(resp: reqwest::Response, provider: &str) -> AppResult<Value> {
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        // Surface the provider's error body (never contains our secret).
        return Err(AppError::internal(format!("{provider} returned {status}: {}", truncate(&text, 400))));
    }
    serde_json::from_str(&text).map_err(|e| AppError::internal(format!("{provider} response parse failed: {e}")))
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max { s.to_string() } else { format!("{}…", &s[..max]) }
}

/// Pull the first balanced JSON object out of a text blob.
pub fn extract_json(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let mut depth = 0usize;
    for (i, ch) in text[start..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&text[start..start + i + 1]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::conversation::{Conversation, ToolCallResult};

    fn tool() -> GrantedTool {
        GrantedTool {
            id: "read_document".into(),
            name: "read_document".into(),
            description: "Read a document".into(),
            input_schema: json!({ "type": "object", "properties": { "documentId": { "type": "string" } } }),
            operation: "read".into(),
            adapter_ref: "local.read_document".into(),
            approval: "never".into(),
            scopes: vec![],
        }
    }

    #[test]
    fn anthropic_request_threads_tools_and_results() {
        let model = ResolvedModel { provider: "anthropic".into(), model_id: "claude-x".into(), credential_ref: None, temperature: Some(0.2) };
        let mut conv = Conversation::new("be helpful", json!({ "documentId": "doc_1" }));
        conv.push(Turn::Assistant {
            text: None,
            calls: vec![PendingToolCall { id: "c1".into(), tool_id: "read_document".into(), args: json!({ "documentId": "doc_1" }) }],
        });
        conv.push(Turn::ToolResults(vec![ToolCallResult { id: "c1".into(), content: json!({ "text": "hi" }), is_error: false }]));

        let req = build_anthropic_request(&model, &conv, &[tool()], &json!({ "type": "object" }), 1024);
        assert_eq!(req["model"], "claude-x");
        assert_eq!(req["temperature"], 0.2);
        assert_eq!(req["tools"][0]["name"], "read_document");
        // user input, assistant tool_use, user tool_result
        assert_eq!(req["messages"].as_array().unwrap().len(), 3);
        assert_eq!(req["messages"][1]["content"][0]["type"], "tool_use");
        assert_eq!(req["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(req["messages"][2]["content"][0]["tool_use_id"], "c1");
    }

    #[test]
    fn parse_anthropic_tool_use_and_final() {
        let tool_use = json!({
            "content": [{ "type": "tool_use", "id": "t1", "name": "read_document", "input": { "documentId": "d" } }],
            "usage": { "input_tokens": 10, "output_tokens": 2 }
        });
        match parse_anthropic_response(&tool_use).unwrap() {
            ModelDecision::ToolCalls { calls, .. } => {
                assert_eq!(calls[0].tool_id, "read_document");
                assert_eq!(calls[0].id, "t1");
            }
            _ => panic!("expected tool calls"),
        }

        let final_text = json!({
            "content": [{ "type": "text", "text": "here: {\"findings\":[\"a\"]}" }],
            "usage": { "input_tokens": 5, "output_tokens": 5 }
        });
        match parse_anthropic_response(&final_text).unwrap() {
            ModelDecision::Final { output, .. } => assert_eq!(output.pointer("/findings/0").unwrap(), "a"),
            _ => panic!("expected final"),
        }
    }

    #[test]
    fn cli_model_id_filters_placeholders() {
        // Real codex/claude model ids pass through.
        assert_eq!(cli_model_id("gpt-5-codex"), Some("gpt-5-codex"));
        assert_eq!(cli_model_id("claude-opus-4-8"), Some("claude-opus-4-8"));
        // Empty and fake/offline placeholders are dropped (use the CLI default).
        assert_eq!(cli_model_id(""), None);
        assert_eq!(cli_model_id("fake-structured"), None);
        assert_eq!(cli_model_id("  "), None);
    }

    #[test]
    fn cli_prompt_includes_input_and_schema() {
        let mut conv = Conversation::new("be concise", json!({ "q": "hi" }));
        conv.push(Turn::RepairFeedback("missing field 'x'".into()));
        let p = build_cli_prompt(&conv, &json!({ "type": "object", "required": ["x"] }));
        assert!(p.contains("be concise"));
        assert!(p.contains("\"q\":\"hi\"") || p.contains("\"q\": \"hi\""));
        assert!(p.contains("missing field 'x'"));
        assert!(p.contains("JSON Schema"));
    }

    #[test]
    fn openai_request_and_parse_roundtrip() {
        let model = ResolvedModel { provider: "openai".into(), model_id: "gpt-x".into(), credential_ref: None, temperature: None };
        let conv = Conversation::new("sys", json!({ "q": 1 }));
        let req = build_openai_request(&model, &conv, &[tool()], &json!({ "type": "object" }));
        assert_eq!(req["model"], "gpt-x");
        assert_eq!(req["response_format"]["type"], "json_object");
        assert_eq!(req["tools"][0]["function"]["name"], "read_document");
        assert_eq!(req["messages"][0]["role"], "system");

        let tool_resp = json!({
            "choices": [{ "message": { "content": null, "tool_calls": [{ "id": "x1", "type": "function", "function": { "name": "read_document", "arguments": "{\"documentId\":\"d\"}" } }] } }],
            "usage": { "prompt_tokens": 7, "completion_tokens": 1 }
        });
        match parse_openai_response(&tool_resp).unwrap() {
            ModelDecision::ToolCalls { calls, .. } => {
                assert_eq!(calls[0].id, "x1");
                assert_eq!(calls[0].args.pointer("/documentId").unwrap(), "d");
            }
            _ => panic!("expected tool calls"),
        }

        let final_resp = json!({
            "choices": [{ "message": { "content": "{\"findings\":[\"z\"]}" } }],
            "usage": { "prompt_tokens": 3, "completion_tokens": 3 }
        });
        match parse_openai_response(&final_resp).unwrap() {
            ModelDecision::Final { output, usage, .. } => {
                assert_eq!(output.pointer("/findings/0").unwrap(), "z");
                assert_eq!(usage.input_tokens, 3);
            }
            _ => panic!("expected final"),
        }
    }
}
