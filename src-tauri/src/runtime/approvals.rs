//! Human-approval gate.
//!
//! When the harness needs a protected action approved it registers a pending
//! approval and awaits a decision delivered over a oneshot channel. A decision
//! is bound to one invocation (run + tool + args hash) with an expiry, and
//! cannot be reused if arguments change. Approvals live only while a run is
//! suspended; persistence (audit) is in `approvals` via `store`.

use crate::db::DEFAULT_WORKSPACE_ID;
use crate::error::{AppError, AppResult};
use crate::util;
use serde::Serialize;
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::oneshot;

/// Default time a run will wait for an approval before expiring.
pub const APPROVAL_TIMEOUT_MS: u64 = 300_000;

#[derive(Debug, Clone)]
pub enum ApprovalDecision {
    Approve,
    Deny { reason: Option<String> },
}

/// Shared registry of in-flight approval waiters, keyed by approval id.
#[derive(Default)]
pub struct ApprovalRegistry {
    waiters: Mutex<HashMap<String, oneshot::Sender<ApprovalDecision>>>,
}

impl ApprovalRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a pending approval and get the receiver the run loop awaits.
    pub fn register(&self, id: String) -> oneshot::Receiver<ApprovalDecision> {
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap().insert(id, tx);
        rx
    }

    /// Deliver a decision to a waiting run. Returns false if nothing is pending.
    pub fn resolve(&self, id: &str, decision: ApprovalDecision) -> bool {
        if let Some(tx) = self.waiters.lock().unwrap().remove(id) {
            tx.send(decision).is_ok()
        } else {
            false
        }
    }

    /// Drop a waiter without delivering (e.g. on expiry/cancel).
    pub fn forget(&self, id: &str) {
        self.waiters.lock().unwrap().remove(id);
    }
}

// --- persistence (audit trail) ------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRow {
    pub id: String,
    pub run_id: String,
    pub tool_id: String,
    pub operation: String,
    pub status: String,
    pub reason: Option<String>,
    pub created_at: String,
    pub expires_at: String,
}

#[allow(clippy::too_many_arguments)]
pub async fn create_pending(
    pool: &SqlitePool,
    id: &str,
    run_id: &str,
    tool_id: &str,
    operation: &str,
    args_hash: &str,
    created_at: &str,
    expires_at: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO approvals (id, run_id, tool_id, operation, args_hash, status, created_at, expires_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7)",
    )
    .bind(id)
    .bind(run_id)
    .bind(tool_id)
    .bind(operation)
    .bind(args_hash)
    .bind(created_at)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_decision(
    pool: &SqlitePool,
    id: &str,
    status: &str,
    reason: Option<&str>,
) -> AppResult<()> {
    sqlx::query("UPDATE approvals SET status = ?1, reason = ?2, decided_at = ?3 WHERE id = ?4")
        .bind(status)
        .bind(reason)
        .bind(util::now_rfc3339())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Look up a pending approval's bound args hash; used to reject stale decisions.
pub async fn pending_args_hash(pool: &SqlitePool, id: &str) -> AppResult<Option<String>> {
    let row = sqlx::query("SELECT args_hash, status FROM approvals WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    match row {
        Some(r) if r.get::<String, _>("status") == "pending" => Ok(Some(r.get("args_hash"))),
        _ => Ok(None),
    }
}

pub async fn list_for_run(pool: &SqlitePool, run_id: &str) -> AppResult<Vec<ApprovalRow>> {
    let rows = sqlx::query(
        "SELECT id, run_id, tool_id, operation, status, reason, created_at, expires_at \
         FROM approvals WHERE run_id = ?1 ORDER BY created_at ASC",
    )
    .bind(run_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| ApprovalRow {
            id: r.get("id"),
            run_id: r.get("run_id"),
            tool_id: r.get("tool_id"),
            operation: r.get("operation"),
            status: r.get("status"),
            reason: r.get("reason"),
            created_at: r.get("created_at"),
            expires_at: r.get("expires_at"),
        })
        .collect())
}

/// Ensure an approval id belongs to this workspace's runs (authorization guard).
pub async fn approval_exists(pool: &SqlitePool, id: &str) -> AppResult<bool> {
    let n: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM approvals a JOIN runs r ON r.id = a.run_id \
         WHERE a.id = ?1 AND r.workspace_id = ?2",
    )
    .bind(id)
    .bind(DEFAULT_WORKSPACE_ID)
    .fetch_optional(pool)
    .await?;
    Ok(n.is_some())
}

/// Return AppError if the stale-decision guard fails.
pub fn ensure_not_stale(expected: Option<String>) -> AppResult<()> {
    match expected {
        Some(_) => Ok(()),
        None => Err(AppError::conflict("approval is no longer pending")),
    }
}
