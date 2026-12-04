//! Run event streaming.
//!
//! Every event is persisted with a monotonic per-run sequence and then pushed to
//! an optional emitter (the Tauri app handle in production; absent in tests). The
//! event vocabulary mirrors the spec: run.started, model.*, tool.*, eval.*,
//! run.status. Durable storage + sequence lets the UI dedupe and rehydrate.

use crate::error::AppResult;
use crate::runtime::store::{self, RunEventDto};
use crate::util;
use serde_json::Value;
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

/// Pushes a persisted event to a live listener. Implemented over the Tauri app
/// handle in `lib.rs`; `None` in headless tests.
pub trait EventEmitter: Send + Sync {
    fn emit(&self, run_id: &str, event: &RunEventDto);
}

/// Interior-mutable sequence so concurrently-running workflow nodes can emit on
/// the same sink without a `&mut` bottleneck. SQLite serializes the writes;
/// the monotonic sequence comes from the atomic counter.
pub struct EventSink {
    pool: SqlitePool,
    run_id: String,
    seq: AtomicI64,
    emitter: Option<Arc<dyn EventEmitter>>,
}

impl EventSink {
    pub fn new(pool: SqlitePool, run_id: String, emitter: Option<Arc<dyn EventEmitter>>) -> Self {
        EventSink { pool, run_id, seq: AtomicI64::new(0), emitter }
    }

    /// Persist then emit an event. Safe to call concurrently (`&self`).
    pub async fn emit(&self, kind: &str, payload: Value) -> AppResult<RunEventDto> {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let at = util::now_rfc3339();
        store::append_event(&self.pool, &self.run_id, seq, kind, &payload, &at).await?;
        let dto = RunEventDto { seq, kind: kind.to_string(), payload, at };
        if let Some(e) = &self.emitter {
            e.emit(&self.run_id, &dto);
        }
        Ok(dto)
    }

    pub fn last_seq(&self) -> i64 {
        self.seq.load(Ordering::SeqCst)
    }
}
