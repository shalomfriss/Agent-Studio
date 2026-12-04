//! Secret storage.
//!
//! Secret *values* live in the OS keychain (via `keyring`); the database holds
//! only references (name + metadata). Manifests reference secrets by name;
//! values are injected into authorized adapters, never into prompts, client
//! code, traces or exports.

use crate::error::{AppError, AppResult};
use crate::util;
use serde::Serialize;
use sqlx::{Row, SqlitePool};

const KEYRING_SERVICE: &str = "dev.agentstudio.secrets";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretRef {
    pub name: String,
    pub description: Option<String>,
    pub has_value: bool,
    pub updated_at: String,
}

fn entry(name: &str) -> AppResult<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, name)
        .map_err(|e| AppError::internal(format!("keychain error: {e}")))
}

/// Store (or replace) a secret value and record its reference metadata.
pub async fn set_secret(
    pool: &SqlitePool,
    name: &str,
    value: &str,
    description: Option<&str>,
) -> AppResult<()> {
    if name.trim().is_empty() {
        return Err(AppError::bad_request("secret name is required"));
    }
    entry(name)?
        .set_password(value)
        .map_err(|e| AppError::internal(format!("cannot store secret: {e}")))?;

    let now = util::now_rfc3339();
    sqlx::query(
        "INSERT INTO secret_refs (name, description, created_at, updated_at) VALUES (?1, ?2, ?3, ?3) \
         ON CONFLICT(name) DO UPDATE SET description = excluded.description, updated_at = excluded.updated_at",
    )
    .bind(name)
    .bind(description)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_secrets(pool: &SqlitePool) -> AppResult<Vec<SecretRef>> {
    let rows = sqlx::query("SELECT name, description, updated_at FROM secret_refs ORDER BY name ASC")
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let name: String = r.get("name");
            let has_value = entry(&name).ok().and_then(|e| e.get_password().ok()).is_some();
            SecretRef {
                name,
                description: r.get("description"),
                has_value,
                updated_at: r.get("updated_at"),
            }
        })
        .collect())
}

pub async fn delete_secret(pool: &SqlitePool, name: &str) -> AppResult<()> {
    if let Ok(e) = entry(name) {
        let _ = e.delete_credential();
    }
    sqlx::query("DELETE FROM secret_refs WHERE name = ?1")
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}

/// Resolve a secret value by name (for injecting into an adapter). Never logged.
pub fn get_secret_value(name: &str) -> Option<String> {
    entry(name).ok().and_then(|e| e.get_password().ok())
}

/// Collect all stored secret values, for redaction of traces/errors.
pub async fn all_secret_values(pool: &SqlitePool) -> Vec<String> {
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM secret_refs")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    names.iter().filter_map(|n| get_secret_value(n)).collect()
}
