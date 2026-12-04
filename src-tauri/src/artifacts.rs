//! Artifact storage.
//!
//! Binary attachments (skill resource files, uploaded inputs) live here, out of
//! prompt state, addressed by id with MIME type, size, content hash and
//! provenance (spec §6). Content is a BLOB in SQLite so the app stays
//! self-contained; a size cap keeps the store sane.

use crate::db::DEFAULT_WORKSPACE_ID;
use crate::error::{AppError, AppResult};
use crate::util;
use serde::Serialize;
use sqlx::{Row, SqlitePool};

/// 8 MiB cap per artifact — skill resources are small text/templates/schemas.
pub const MAX_ARTIFACT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactMeta {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size: i64,
    pub content_hash: String,
    pub created_at: String,
}

pub async fn create(
    pool: &SqlitePool,
    name: &str,
    mime_type: &str,
    content: Vec<u8>,
) -> AppResult<ArtifactMeta> {
    if content.len() > MAX_ARTIFACT_BYTES {
        return Err(AppError::bad_request(format!(
            "file is {} bytes; the limit is {} bytes",
            content.len(),
            MAX_ARTIFACT_BYTES
        )));
    }
    let safe_name = sanitize_name(name);
    let id = util::new_id("art");
    let size = content.len() as i64;
    let content_hash = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(&content);
        format!("sha256:{:x}", h.finalize())
    };
    let created_at = util::now_rfc3339();
    let mime = if mime_type.is_empty() { "application/octet-stream" } else { mime_type };

    sqlx::query(
        "INSERT INTO artifacts (id, workspace_id, name, mime_type, size, content_hash, provenance, content, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'upload', ?7, ?8)",
    )
    .bind(&id)
    .bind(DEFAULT_WORKSPACE_ID)
    .bind(&safe_name)
    .bind(mime)
    .bind(size)
    .bind(&content_hash)
    .bind(&content)
    .bind(&created_at)
    .execute(pool)
    .await?;

    Ok(ArtifactMeta { id, name: safe_name, mime_type: mime.to_string(), size, content_hash, created_at })
}

pub async fn meta(pool: &SqlitePool, id: &str) -> AppResult<ArtifactMeta> {
    let row = sqlx::query(
        "SELECT id, name, mime_type, size, content_hash, created_at FROM artifacts WHERE id = ?1 AND workspace_id = ?2",
    )
    .bind(id)
    .bind(DEFAULT_WORKSPACE_ID)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::not_found("artifact not found"))?;
    Ok(ArtifactMeta {
        id: row.get("id"),
        name: row.get("name"),
        mime_type: row.get("mime_type"),
        size: row.get("size"),
        content_hash: row.get("content_hash"),
        created_at: row.get("created_at"),
    })
}

/// Return artifact content decoded as UTF-8 text, for safe previews. Errors if
/// the content is not valid text.
pub async fn text(pool: &SqlitePool, id: &str) -> AppResult<String> {
    let row = sqlx::query("SELECT content FROM artifacts WHERE id = ?1 AND workspace_id = ?2")
        .bind(id)
        .bind(DEFAULT_WORKSPACE_ID)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::not_found("artifact not found"))?;
    let bytes: Vec<u8> = row.get("content");
    String::from_utf8(bytes).map_err(|_| AppError::bad_request("artifact is not UTF-8 text"))
}

pub async fn delete(pool: &SqlitePool, id: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM artifacts WHERE id = ?1 AND workspace_id = ?2")
        .bind(id)
        .bind(DEFAULT_WORKSPACE_ID)
        .execute(pool)
        .await?;
    Ok(())
}

/// Strip path components and unsafe characters (block untrusted file paths).
fn sanitize_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "file".to_string()
    } else {
        trimmed
    }
}
