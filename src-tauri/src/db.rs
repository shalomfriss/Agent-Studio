//! Database pool + migrations.
//!
//! SQLite for the local MVP behind an sqlx pool. The spec calls for "migrations
//! and storage abstractions for PostgreSQL later"; keeping all access behind the
//! repository layer (see `registry`) preserves that path.

use crate::error::{AppError, AppResult};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::str::FromStr;

pub const DEFAULT_WORKSPACE_ID: &str = "ws_local";

/// Open (and create if needed) the SQLite database at `path`, run migrations and
/// seed the default local workspace.
pub async fn init_pool(path: &PathBuf) -> AppResult<SqlitePool> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::internal(format!("cannot create data dir: {e}")))?;
    }

    let url = format!("sqlite://{}", path.to_string_lossy());
    let options = SqliteConnectOptions::from_str(&url)
        .map_err(|e| AppError::internal(format!("bad sqlite url: {e}")))?
        .create_if_missing(true)
        .foreign_keys(true);

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .map_err(|e| AppError::internal(format!("cannot open database: {e}")))?;

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .map_err(|e| AppError::internal(format!("migration failed: {e}")))?;

    seed_default_workspace(&pool).await?;
    Ok(pool)
}

async fn seed_default_workspace(pool: &SqlitePool) -> AppResult<()> {
    let now = crate::util::now_rfc3339();
    sqlx::query(
        "INSERT OR IGNORE INTO workspaces (id, name, created_at) VALUES (?1, ?2, ?3)",
    )
    .bind(DEFAULT_WORKSPACE_ID)
    .bind("Local Workspace")
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}
