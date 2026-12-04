//! Run persistence + transport DTOs.
//!
//! Runs and run_events are written transactionally where possible; the UI
//! rehydrates from (run_id, seq) and treats a closed stream as non-authoritative
//! until it sees a terminal event.

use crate::db::DEFAULT_WORKSPACE_ID;
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    AwaitingApproval,
    Succeeded,
    Failed,
    Canceled,
    TimedOut,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RunStatus::Queued => "queued",
            RunStatus::Running => "running",
            RunStatus::AwaitingApproval => "awaiting_approval",
            RunStatus::Succeeded => "succeeded",
            RunStatus::Failed => "failed",
            RunStatus::Canceled => "canceled",
            RunStatus::TimedOut => "timed_out",
        }
    }
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            RunStatus::Succeeded | RunStatus::Failed | RunStatus::Canceled | RunStatus::TimedOut
        )
    }
}

/// Budget + observed usage. Maxima are copied from the agent at run start so a
/// pinned run records the limits it actually enforced.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub turns: u32,
    pub max_turns: u32,
    pub tool_calls: u32,
    pub max_tool_calls: u32,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub max_input_tokens: u32,
    pub max_output_tokens: u32,
    pub elapsed_ms: u64,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub id: String,
    pub agent_id: Option<String>,
    pub agent_version: Option<String>,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub created_at: String,
    pub ended_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetail {
    pub id: String,
    pub agent_id: Option<String>,
    pub agent_version: Option<String>,
    pub name: String,
    pub kind: String,
    pub parent_run_id: Option<String>,
    pub node_id: Option<String>,
    pub ephemeral: bool,
    pub status: String,
    pub input: Value,
    pub output: Option<Value>,
    pub error: Option<Value>,
    pub usage: Option<Value>,
    pub created_at: String,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEventDto {
    pub seq: i64,
    pub kind: String,
    pub payload: Value,
    pub at: String,
}

#[allow(clippy::too_many_arguments)]
pub async fn create_run(
    pool: &SqlitePool,
    id: &str,
    agent_id: Option<&str>,
    agent_version: Option<&str>,
    ephemeral: bool,
    snapshot: &Value,
    input: &Value,
    usage: &Usage,
    created_at: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO runs (id, workspace_id, agent_id, agent_version, ephemeral, snapshot, input, status, usage, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued', ?8, ?9)",
    )
    .bind(id)
    .bind(DEFAULT_WORKSPACE_ID)
    .bind(agent_id)
    .bind(agent_version)
    .bind(ephemeral as i64)
    .bind(serde_json::to_string(snapshot)?)
    .bind(serde_json::to_string(input)?)
    .bind(serde_json::to_string(usage)?)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// Tag a run with its kind + lineage (workflow runs and child agent runs).
pub async fn mark_run_lineage(
    pool: &SqlitePool,
    id: &str,
    kind: &str,
    parent_run_id: Option<&str>,
    node_id: Option<&str>,
) -> AppResult<()> {
    sqlx::query("UPDATE runs SET kind = ?1, parent_run_id = ?2, node_id = ?3 WHERE id = ?4")
        .bind(kind)
        .bind(parent_run_id)
        .bind(node_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_status(pool: &SqlitePool, id: &str, status: RunStatus) -> AppResult<()> {
    sqlx::query("UPDATE runs SET status = ?1 WHERE id = ?2")
        .bind(status.as_str())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn update_usage(pool: &SqlitePool, id: &str, usage: &Usage) -> AppResult<()> {
    sqlx::query("UPDATE runs SET usage = ?1 WHERE id = ?2")
        .bind(serde_json::to_string(usage)?)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn finish_run(
    pool: &SqlitePool,
    id: &str,
    status: RunStatus,
    output: Option<&Value>,
    error: Option<&TerminalError>,
    usage: &Usage,
    ended_at: &str,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE runs SET status = ?1, output = ?2, error = ?3, usage = ?4, ended_at = ?5 WHERE id = ?6",
    )
    .bind(status.as_str())
    .bind(output.map(|v| serde_json::to_string(v).unwrap_or_default()))
    .bind(match error {
        Some(e) => Some(serde_json::to_string(e)?),
        None => None,
    })
    .bind(serde_json::to_string(usage)?)
    .bind(ended_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn append_event(
    pool: &SqlitePool,
    run_id: &str,
    seq: i64,
    kind: &str,
    payload: &Value,
    at: &str,
) -> AppResult<()> {
    sqlx::query("INSERT INTO run_events (run_id, seq, kind, payload, at) VALUES (?1, ?2, ?3, ?4, ?5)")
        .bind(run_id)
        .bind(seq)
        .bind(kind)
        .bind(serde_json::to_string(payload)?)
        .bind(at)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn get_run(pool: &SqlitePool, id: &str) -> AppResult<RunDetail> {
    let row = sqlx::query(
        "SELECT id, agent_id, agent_version, kind, parent_run_id, node_id, ephemeral, snapshot, input, status, output, error, usage, created_at, ended_at \
         FROM runs WHERE id = ?1 AND workspace_id = ?2",
    )
    .bind(id)
    .bind(DEFAULT_WORKSPACE_ID)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::not_found(format!("run {id} not found")))?;

    let snapshot: String = row.get("snapshot");
    let name = serde_json::from_str::<Value>(&snapshot)
        .ok()
        .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .unwrap_or_else(|| "Agent".into());

    Ok(RunDetail {
        id: row.get("id"),
        agent_id: row.get("agent_id"),
        agent_version: row.get("agent_version"),
        name,
        kind: row.get("kind"),
        parent_run_id: row.get("parent_run_id"),
        node_id: row.get("node_id"),
        ephemeral: row.get::<i64, _>("ephemeral") != 0,
        status: row.get("status"),
        input: parse(row.get::<String, _>("input")),
        output: opt_parse(row.get::<Option<String>, _>("output")),
        error: opt_parse(row.get::<Option<String>, _>("error")),
        usage: opt_parse(row.get::<Option<String>, _>("usage")),
        created_at: row.get("created_at"),
        ended_at: row.get("ended_at"),
    })
}

pub async fn list_run_events(
    pool: &SqlitePool,
    run_id: &str,
    after_seq: i64,
) -> AppResult<Vec<RunEventDto>> {
    let rows = sqlx::query(
        "SELECT seq, kind, payload, at FROM run_events WHERE run_id = ?1 AND seq > ?2 ORDER BY seq ASC",
    )
    .bind(run_id)
    .bind(after_seq)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| RunEventDto {
            seq: r.get("seq"),
            kind: r.get("kind"),
            payload: parse(r.get::<String, _>("payload")),
            at: r.get("at"),
        })
        .collect())
}

pub async fn list_runs(
    pool: &SqlitePool,
    agent_id: Option<&str>,
    kind: Option<&str>,
) -> AppResult<Vec<RunSummary>> {
    // Top-level runs only (exclude child agent runs spawned by workflow nodes).
    let mut sql = String::from(
        "SELECT id, agent_id, agent_version, kind, snapshot, status, created_at, ended_at \
         FROM runs WHERE workspace_id = ?1 AND parent_run_id IS NULL",
    );
    if agent_id.is_some() {
        sql.push_str(" AND agent_id = ?2");
    }
    if kind.is_some() {
        sql.push_str(if agent_id.is_some() { " AND kind = ?3" } else { " AND kind = ?2" });
    }
    sql.push_str(" ORDER BY created_at DESC LIMIT 100");

    let mut q = sqlx::query(&sql).bind(DEFAULT_WORKSPACE_ID);
    if let Some(a) = agent_id {
        q = q.bind(a);
    }
    if let Some(k) = kind {
        q = q.bind(k);
    }
    let rows = q.fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let snapshot: String = r.get("snapshot");
            let name = serde_json::from_str::<Value>(&snapshot)
                .ok()
                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .unwrap_or_else(|| "Agent".into());
            RunSummary {
                id: r.get("id"),
                agent_id: r.get("agent_id"),
                agent_version: r.get("agent_version"),
                name,
                kind: r.get("kind"),
                status: r.get("status"),
                created_at: r.get("created_at"),
                ended_at: r.get("ended_at"),
            }
        })
        .collect())
}

/// Child agent runs spawned by a workflow's nodes.
pub async fn list_child_runs(pool: &SqlitePool, parent_run_id: &str) -> AppResult<Vec<RunSummary>> {
    let rows = sqlx::query(
        "SELECT id, agent_id, agent_version, kind, node_id, snapshot, status, created_at, ended_at \
         FROM runs WHERE parent_run_id = ?1 ORDER BY created_at ASC",
    )
    .bind(parent_run_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let snapshot: String = r.get("snapshot");
            let name = serde_json::from_str::<Value>(&snapshot)
                .ok()
                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .unwrap_or_else(|| "Agent".into());
            RunSummary {
                id: r.get("id"),
                agent_id: r.get("agent_id"),
                agent_version: r.get("agent_version"),
                name,
                kind: r.get("kind"),
                status: r.get("status"),
                created_at: r.get("created_at"),
                ended_at: r.get("ended_at"),
            }
        })
        .collect())
}

fn parse(s: String) -> Value {
    serde_json::from_str(&s).unwrap_or(Value::Null)
}
fn opt_parse(s: Option<String>) -> Option<Value> {
    s.and_then(|s| serde_json::from_str(&s).ok())
}
