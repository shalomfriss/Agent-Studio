//! Minimal MCP (Model Context Protocol) client — local **stdio** servers only.
//!
//! Speaks newline-delimited JSON-RPC 2.0 to a server we spawn (`command` +
//! `args` + env resolved from the keychain): `initialize` → `tools/list` /
//! `tools/call`. This is what lets an agent use tools from an MCP server the
//! user defines locally (filesystem, fetch, git, …). Remote http/sse transports
//! are not supported in this build and fail with a clear message.
//!
//! A session is opened per operation and the child is killed on drop — simple
//! and correct; stdio servers are cheap to start.

use crate::error::{AppError, AppResult};
use crate::secrets;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const PROTOCOL_VERSION: &str = "2024-11-05";
const OP_TIMEOUT: Duration = Duration::from_secs(60);

/// Connection details for an MCP server, parsed from a published `mcp` body.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    #[serde(default = "default_transport")]
    pub transport: String, // "stdio" | "http" | "sse"
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Names of keychain secrets passed to the process as env vars.
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub url: String,
}

fn default_transport() -> String {
    "stdio".into()
}

impl McpServerConfig {
    pub fn from_body(body: &Value) -> Self {
        serde_json::from_value(body.clone()).unwrap_or(McpServerConfig {
            transport: "stdio".into(),
            command: String::new(),
            args: vec![],
            env: vec![],
            url: String::new(),
        })
    }
}

/// A tool advertised by an MCP server.
#[derive(Debug, Clone, Serialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// List the tools an MCP server exposes.
pub async fn list_tools(cfg: &McpServerConfig) -> AppResult<Vec<McpTool>> {
    let mut session = Session::open(cfg).await?;
    let result = session.request("tools/list", json!({})).await?;
    let tools = result.get("tools").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    Ok(tools
        .iter()
        .map(|t| McpTool {
            name: t.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            description: t.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            input_schema: t.get("inputSchema").cloned().unwrap_or(json!({ "type": "object" })),
        })
        .collect())
}

/// Call a tool on an MCP server and return a JSON-friendly result.
pub async fn call_tool(cfg: &McpServerConfig, name: &str, args: &Value) -> AppResult<Value> {
    let mut session = Session::open(cfg).await?;
    let result = session.request("tools/call", json!({ "name": name, "arguments": args })).await?;
    Ok(normalize_result(result))
}

/// Flatten an MCP tool-call result (a list of content blocks) into `{ text,
/// isError }`, matching the shape local tools return.
fn normalize_result(result: Value) -> Value {
    let Some(content) = result.get("content").and_then(|v| v.as_array()) else {
        return result;
    };
    let mut texts = Vec::new();
    for block in content {
        if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
            texts.push(t.to_string());
        } else {
            texts.push(block.to_string());
        }
    }
    let is_error = result.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
    json!({ "text": texts.join("\n"), "isError": is_error })
}

// ---------------------------------------------------------------------------

struct Session {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
    next_id: i64,
}

impl Session {
    async fn open(cfg: &McpServerConfig) -> AppResult<Session> {
        if cfg.transport != "stdio" {
            return Err(AppError::bad_request(format!(
                "MCP transport '{}' is not supported yet — only local stdio servers",
                cfg.transport
            )));
        }
        if cfg.command.trim().is_empty() {
            return Err(AppError::bad_request("MCP server has no command to launch"));
        }

        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args);
        // Inherit the parent env, plus any keychain-sourced secrets by name.
        for name in &cfg.env {
            if let Some(val) = secrets::get_secret_value(name) {
                cmd.env(name, val);
            }
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());

        let mut child = cmd.spawn().map_err(|e| {
            AppError::internal(format!("could not start MCP server '{}': {e}", cfg.command))
        })?;
        let stdin = child.stdin.take().ok_or_else(|| AppError::internal("MCP stdin unavailable"))?;
        let stdout = child.stdout.take().ok_or_else(|| AppError::internal("MCP stdout unavailable"))?;

        let mut session = Session { child, stdin, reader: BufReader::new(stdout), next_id: 0 };
        session.initialize().await?;
        Ok(session)
    }

    async fn initialize(&mut self) -> AppResult<()> {
        let id = self.next();
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "agent-studio", "version": "1.0.0" }
            }
        }))
        .await?;
        let _ = self.read_result(id).await?;
        // Required follow-up notification (no id, no response).
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await
    }

    async fn request(&mut self, method: &str, params: Value) -> AppResult<Value> {
        let id = self.next();
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        self.read_result(id).await
    }

    async fn send(&mut self, msg: &Value) -> AppResult<()> {
        let mut line = serde_json::to_string(msg).map_err(|e| AppError::internal(format!("mcp encode: {e}")))?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.map_err(|e| AppError::internal(format!("mcp write: {e}")))?;
        self.stdin.flush().await.map_err(|e| AppError::internal(format!("mcp flush: {e}")))
    }

    /// Read lines until the response with our request id arrives (skipping the
    /// server's notifications/log lines), bounded by a timeout.
    async fn read_result(&mut self, id: i64) -> AppResult<Value> {
        loop {
            let mut line = String::new();
            let n = tokio::time::timeout(OP_TIMEOUT, self.reader.read_line(&mut line))
                .await
                .map_err(|_| AppError::internal("MCP server timed out"))?
                .map_err(|e| AppError::internal(format!("MCP read error: {e}")))?;
            if n == 0 {
                return Err(AppError::internal("MCP server closed the connection"));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(trimmed) else { continue };
            if msg.get("id").and_then(|v| v.as_i64()) == Some(id) {
                if let Some(err) = msg.get("error") {
                    let detail = err.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    return Err(AppError::internal(format!("MCP server error: {detail}")));
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
            // otherwise a notification or unrelated id — keep reading
        }
    }

    fn next(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}
