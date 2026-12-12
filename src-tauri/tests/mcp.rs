//! Live MCP stdio client test. Spawns a tiny local FastMCP server and exercises
//! the Rust client (`runtime::mcp`) end to end. Ignored by default because it
//! needs a Python with the `mcp` package (the repo's `backend/.venv` from the
//! preserved Python branch satisfies it):
//!
//!   cargo test --test mcp -- --ignored

use agent_studio_lib::runtime::mcp::{self, McpServerConfig};
use std::path::PathBuf;

const ECHO_SERVER: &str = r#"
from mcp.server.fastmcp import FastMCP
mcp = FastMCP("echo")

@mcp.tool()
def echo(text: str) -> str:
    "Echo back the provided text."
    return f"echo: {text}"

if __name__ == "__main__":
    mcp.run()
"#;

#[tokio::test]
#[ignore = "spawns a local python MCP server; needs backend/.venv with the mcp package"]
async fn lists_and_calls_echo_tool() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let python = repo.join("backend/.venv/bin/python");
    assert!(python.is_file(), "expected a python at {python:?}");

    let script = std::env::temp_dir().join("agent_studio_echo_mcp.py");
    std::fs::write(&script, ECHO_SERVER).unwrap();

    let cfg = McpServerConfig {
        transport: "stdio".into(),
        command: python.to_string_lossy().into_owned(),
        args: vec![script.to_string_lossy().into_owned()],
        env: vec![],
        url: String::new(),
    };

    let tools = mcp::list_tools(&cfg).await.expect("list_tools");
    assert!(tools.iter().any(|t| t.name == "echo"), "echo tool not discovered: {tools:?}");

    let res = mcp::call_tool(&cfg, "echo", &serde_json::json!({ "text": "hi from rust" }))
        .await
        .expect("call_tool");
    assert_eq!(res.get("text").and_then(|v| v.as_str()).unwrap(), "echo: hi from rust");
}
