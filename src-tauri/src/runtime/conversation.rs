//! Provider-neutral conversation state.
//!
//! The run loop maintains a `Conversation` and hands it to whichever model
//! adapter is configured. Each adapter translates it to its own wire format
//! (Anthropic `tool_use`/`tool_result` blocks, OpenAI `tool_calls`/`tool` role).
//! This is what lets real providers do multi-turn tool calling — the loop threads
//! every assistant turn and tool result back into the history.

use serde::Serialize;
use serde_json::Value;

/// One tool call proposed by the model in an assistant turn.
#[derive(Debug, Clone, Serialize)]
pub struct PendingToolCall {
    /// Provider-assigned call id (used to correlate the result).
    pub id: String,
    pub tool_id: String,
    pub args: Value,
}

/// The result of executing a tool call, fed back to the model.
#[derive(Debug, Clone)]
pub struct ToolCallResult {
    pub id: String,
    pub content: Value,
    pub is_error: bool,
}

/// An ordered exchange in the conversation after the initial user input.
#[derive(Debug, Clone)]
pub enum Turn {
    /// A model turn: optional prose plus any tool calls it requested.
    Assistant { text: Option<String>, calls: Vec<PendingToolCall> },
    /// Results for the immediately preceding assistant tool calls.
    ToolResults(Vec<ToolCallResult>),
    /// Validation feedback appended to drive a bounded repair attempt.
    RepairFeedback(String),
}

#[derive(Debug, Clone)]
pub struct Conversation {
    pub instructions: String,
    pub input: Value,
    pub turns: Vec<Turn>,
}

impl Conversation {
    pub fn new(instructions: impl Into<String>, input: Value) -> Self {
        Conversation { instructions: instructions.into(), input, turns: Vec::new() }
    }

    pub fn push(&mut self, turn: Turn) {
        self.turns.push(turn);
    }

    /// Number of assistant turns that requested at least one tool call.
    pub fn tool_call_turns(&self) -> u32 {
        self.turns
            .iter()
            .filter(|t| matches!(t, Turn::Assistant { calls, .. } if !calls.is_empty()))
            .count() as u32
    }

    /// Whether a repair has been requested (used by the fake adapter).
    pub fn is_repairing(&self) -> bool {
        self.turns.iter().any(|t| matches!(t, Turn::RepairFeedback(_)))
    }

    /// Content of the most recent tool result, if any (fake adapter evidence).
    pub fn last_tool_result(&self) -> Option<&Value> {
        self.turns.iter().rev().find_map(|t| match t {
            Turn::ToolResults(rs) => rs.first().map(|r| &r.content),
            _ => None,
        })
    }
}
