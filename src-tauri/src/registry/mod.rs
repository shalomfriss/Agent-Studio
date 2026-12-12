//! Resource registry: identity, drafts, immutable versions and dependencies.
//!
//! All persistence goes through this layer so the SQLite backing store can be
//! swapped for Postgres later without touching command handlers. Drafts save
//! with optimistic concurrency (revision check → 409 on conflict); publish
//! validates, pins every dependency, canonicalizes + hashes, and writes an
//! immutable snapshot transactionally.

pub mod refs;
pub mod templates;
pub mod validate;

use crate::contracts::{ResourceKind, ResourceStatus, VersionRef};
use crate::db::DEFAULT_WORKSPACE_ID;
use crate::error::{AppError, AppResult, FieldError};
use crate::util;
use serde::Serialize;
use serde_json::Value;
use sqlx::{Row, SqlitePool};

pub use refs::{HealthReport, MissingRef};
pub use validate::{Issue, Severity, ValidationResult};

// ---------------------------------------------------------------------------
// DTOs returned across the IPC boundary (camelCase for the TS frontend).
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSummary {
    pub id: String,
    pub kind: String,
    pub slug: String,
    pub name: String,
    pub status: String,
    pub latest_version: Option<String>,
    pub updated_at: String,
    pub has_draft: bool,
    pub draft_revision: Option<i64>,
    /// True when this resource references a resource that no longer exists —
    /// it is disabled until the user removes or re-adds the missing dependency.
    pub broken: bool,
    pub missing: Vec<MissingRef>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftResource {
    pub id: String,
    pub kind: String,
    pub slug: String,
    pub name: String,
    pub status: String,
    /// 0 means "no draft persisted yet" (editing a published resource).
    pub revision: i64,
    pub latest_version: Option<String>,
    pub has_draft: bool,
    pub body: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub version: String,
    pub content_hash: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishResult {
    pub version: String,
    pub content_hash: String,
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

pub async fn list(
    pool: &SqlitePool,
    kind: Option<ResourceKind>,
    query: Option<String>,
    status: Option<ResourceStatus>,
) -> AppResult<Vec<ResourceSummary>> {
    let mut sql = String::from(
        "SELECT r.id, r.kind, r.slug, r.name, r.status, r.latest_version, r.updated_at, \
         d.revision AS draft_revision \
         FROM resources r LEFT JOIN drafts d ON d.resource_id = r.id \
         WHERE r.workspace_id = ?1",
    );
    if kind.is_some() {
        sql.push_str(" AND r.kind = ?2");
    }
    sql.push_str(" ORDER BY r.updated_at DESC");

    let mut q = sqlx::query(&sql).bind(DEFAULT_WORKSPACE_ID);
    if let Some(k) = kind {
        q = q.bind(k.as_str());
    }
    let rows = q.fetch_all(pool).await?;

    // Set of all existing resource ids, to detect dangling references cheaply.
    let existing = existing_ids(pool).await?;

    let query_lc = query.as_ref().map(|s| s.to_lowercase());
    let mut out = Vec::new();
    for row in rows {
        let name: String = row.get("name");
        let slug: String = row.get("slug");
        let row_status: String = row.get("status");

        if let Some(st) = status {
            if row_status != st.as_str() {
                continue;
            }
        }
        if let Some(q) = &query_lc {
            if !name.to_lowercase().contains(q) && !slug.to_lowercase().contains(q) {
                continue;
            }
        }
        let id: String = row.get("id");
        let kind_str: String = row.get("kind");
        let draft_revision: Option<i64> = row.get("draft_revision");
        let latest_version: Option<String> = row.get("latest_version");

        let missing = missing_refs(pool, &id, &kind_str, draft_revision.is_some(), latest_version.as_deref(), &existing).await;

        out.push(ResourceSummary {
            id,
            kind: kind_str,
            slug,
            name,
            status: row_status,
            latest_version,
            updated_at: row.get("updated_at"),
            has_draft: draft_revision.is_some(),
            draft_revision,
            broken: !missing.is_empty(),
            missing,
        });
    }
    Ok(out)
}

/// Set of all resource ids in the workspace.
async fn existing_ids(pool: &SqlitePool) -> AppResult<std::collections::HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM resources WHERE workspace_id = ?1")
        .bind(DEFAULT_WORKSPACE_ID)
        .fetch_all(pool)
        .await?;
    Ok(ids.into_iter().collect())
}

/// Effective body for a resource: its draft if present, else its latest
/// published version. None if neither exists.
async fn effective_body(
    pool: &SqlitePool,
    id: &str,
    has_draft: bool,
    latest_version: Option<&str>,
) -> Option<Value> {
    if has_draft {
        let body: Option<String> = sqlx::query_scalar("SELECT body FROM drafts WHERE resource_id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
        if let Some(b) = body {
            return serde_json::from_str(&b).ok();
        }
    }
    if let Some(v) = latest_version {
        return load_version_body(pool, id, v).await.ok();
    }
    None
}

/// Compute a resource's missing (dangling) references.
async fn missing_refs(
    pool: &SqlitePool,
    id: &str,
    kind_str: &str,
    has_draft: bool,
    latest_version: Option<&str>,
    existing: &std::collections::HashSet<String>,
) -> Vec<MissingRef> {
    let Some(kind) = ResourceKind::from_str(kind_str) else { return Vec::new() };
    let Some(body) = effective_body(pool, id, has_draft, latest_version).await else { return Vec::new() };
    refs::collect_refs(kind, &body)
        .into_iter()
        .filter(|r| !existing.contains(&r.id))
        .map(|r| MissingRef { id: r.id, path: r.path, rel: r.rel })
        .collect()
}

/// Health report for a single resource (its own dangling references).
pub async fn health(pool: &SqlitePool, id: &str) -> AppResult<HealthReport> {
    let row = sqlx::query(
        "SELECT r.kind, r.latest_version, (d.resource_id IS NOT NULL) AS has_draft \
         FROM resources r LEFT JOIN drafts d ON d.resource_id = r.id \
         WHERE r.id = ?1 AND r.workspace_id = ?2",
    )
    .bind(id)
    .bind(DEFAULT_WORKSPACE_ID)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::not_found(format!("resource {id} not found")))?;

    let kind_str: String = row.get("kind");
    let latest_version: Option<String> = row.get("latest_version");
    let has_draft: bool = row.get::<i64, _>("has_draft") != 0;
    let existing = existing_ids(pool).await?;
    let missing = missing_refs(pool, id, &kind_str, has_draft, latest_version.as_deref(), &existing).await;
    Ok(HealthReport { ok: missing.is_empty(), missing })
}

/// Resources whose current body references `id` (its dependents). Used to warn
/// the user before deleting an interconnected resource.
pub async fn dependents(pool: &SqlitePool, id: &str) -> AppResult<Vec<ResourceSummary>> {
    let all = list(pool, None, None, None).await?;
    let mut out = Vec::new();
    for r in all {
        if r.id == id {
            continue;
        }
        let kind = match ResourceKind::from_str(&r.kind) {
            Some(k) => k,
            None => continue,
        };
        if let Some(body) = effective_body(pool, &r.id, r.has_draft, r.latest_version.as_deref()).await {
            if refs::collect_refs(kind, &body).iter().any(|rf| rf.id == id) {
                out.push(r);
            }
        }
    }
    Ok(out)
}

/// Hard-delete a resource and everything it owns (drafts, versions, dependency
/// pins cascade). Prior runs keep their pinned snapshots and remain readable.
pub async fn delete(pool: &SqlitePool, id: &str) -> AppResult<()> {
    let affected = sqlx::query("DELETE FROM resources WHERE id = ?1 AND workspace_id = ?2")
        .bind(id)
        .bind(DEFAULT_WORKSPACE_ID)
        .execute(pool)
        .await?
        .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found(format!("resource {id} not found")));
    }
    Ok(())
}

/// Fetch an editable draft. If no draft exists but a published version does,
/// return the latest published body at revision 0 (first save creates a draft).
pub async fn get(pool: &SqlitePool, id: &str) -> AppResult<DraftResource> {
    let res = sqlx::query(
        "SELECT id, kind, slug, name, status, latest_version FROM resources WHERE id = ?1 AND workspace_id = ?2",
    )
    .bind(id)
    .bind(DEFAULT_WORKSPACE_ID)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::not_found(format!("resource {id} not found")))?;

    let kind: String = res.get("kind");
    let slug: String = res.get("slug");
    let name: String = res.get("name");
    let status: String = res.get("status");
    let latest_version: Option<String> = res.get("latest_version");

    let draft = sqlx::query("SELECT revision, body FROM drafts WHERE resource_id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;

    if let Some(d) = draft {
        let revision: i64 = d.get("revision");
        let body_str: String = d.get("body");
        let body: Value = serde_json::from_str(&body_str)?;
        return Ok(DraftResource {
            id: res.get("id"),
            kind,
            slug,
            name,
            status,
            revision,
            latest_version,
            has_draft: true,
            body,
        });
    }

    // No draft: synthesize from latest published version if any.
    let body = match &latest_version {
        Some(v) => load_version_body(pool, id, v).await?,
        None => return Err(AppError::not_found(format!("resource {id} has no draft or version"))),
    };
    Ok(DraftResource {
        id: res.get("id"),
        kind,
        slug,
        name,
        status,
        revision: 0,
        latest_version,
        has_draft: false,
        body,
    })
}

/// Resolve a published body by id at an explicit version, or the latest when
/// `version` is None. Returns None if nothing is published. Used by the harness
/// to resolve pinned tool/model definitions at run time.
pub async fn get_published_body(
    pool: &SqlitePool,
    id: &str,
    version: Option<&str>,
) -> AppResult<Option<Value>> {
    let resolved = match version {
        Some(v) => Some(v.to_string()),
        None => sqlx::query_scalar::<_, Option<String>>(
            "SELECT latest_version FROM resources WHERE id = ?1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .flatten(),
    };
    match resolved {
        Some(v) => Ok(Some(load_version_body(pool, id, &v).await?)),
        None => Ok(None),
    }
}

async fn load_version_body(pool: &SqlitePool, id: &str, version: &str) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT body FROM resource_versions WHERE resource_id = ?1 AND version = ?2",
    )
    .bind(id)
    .bind(version)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::not_found(format!("version {version} of {id} not found")))?;
    let body_str: String = row.get("body");
    Ok(serde_json::from_str(&body_str)?)
}

pub async fn list_versions(pool: &SqlitePool, id: &str) -> AppResult<Vec<VersionInfo>> {
    let rows = sqlx::query(
        "SELECT version, content_hash, created_at FROM resource_versions \
         WHERE resource_id = ?1 ORDER BY created_at DESC",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| VersionInfo {
            version: r.get("version"),
            content_hash: r.get("content_hash"),
            created_at: r.get("created_at"),
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Mutations
// ---------------------------------------------------------------------------

pub async fn create(pool: &SqlitePool, kind: ResourceKind, name: &str) -> AppResult<DraftResource> {
    let name = if name.trim().is_empty() { "Untitled" } else { name.trim() };
    let id = util::new_id(kind.as_str());
    let slug = unique_slug(pool, kind, &util::slugify(name)).await?;
    let now = util::now_rfc3339();
    let body = templates::blank_body(kind, &id, name, &slug);
    let body_str = serde_json::to_string(&body)?;

    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO resources (id, workspace_id, kind, slug, name, status, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 'draft', ?6, ?6)",
    )
    .bind(&id)
    .bind(DEFAULT_WORKSPACE_ID)
    .bind(kind.as_str())
    .bind(&slug)
    .bind(name)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO drafts (resource_id, revision, body, updated_at) VALUES (?1, 1, ?2, ?3)",
    )
    .bind(&id)
    .bind(&body_str)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(DraftResource {
        id,
        kind: kind.as_str().to_string(),
        slug,
        name: name.to_string(),
        status: "draft".into(),
        revision: 1,
        latest_version: None,
        has_draft: true,
        body,
    })
}

/// Save a draft with optimistic concurrency. `expected_revision` of 0 means the
/// caller believes no draft exists yet (first edit of a published resource).
pub async fn save_draft(
    pool: &SqlitePool,
    id: &str,
    expected_revision: i64,
    body: Value,
) -> AppResult<i64> {
    // Confirm the resource exists and is not archived.
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM resources WHERE id = ?1 AND workspace_id = ?2")
            .bind(id)
            .bind(DEFAULT_WORKSPACE_ID)
            .fetch_optional(pool)
            .await?;
    let status = status.ok_or_else(|| AppError::not_found(format!("resource {id} not found")))?;
    if status == ResourceStatus::Archived.as_str() {
        return Err(AppError::conflict("cannot edit an archived resource"));
    }

    let body_str = serde_json::to_string(&body)?;
    let now = util::now_rfc3339();

    // Keep the denormalised name/slug on the resource row in sync.
    let (name, slug) = (
        body.get("name").and_then(|v| v.as_str()).map(str::to_string),
        body.get("slug").and_then(|v| v.as_str()).map(str::to_string),
    );

    let mut tx = pool.begin().await?;

    let existing: Option<i64> =
        sqlx::query_scalar("SELECT revision FROM drafts WHERE resource_id = ?1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;

    let new_revision = match existing {
        None => {
            if expected_revision != 0 {
                return Err(AppError::conflict(
                    "draft was removed or published since you loaded it",
                ));
            }
            sqlx::query(
                "INSERT INTO drafts (resource_id, revision, body, updated_at) VALUES (?1, 1, ?2, ?3)",
            )
            .bind(id)
            .bind(&body_str)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
            1
        }
        Some(current) => {
            if current != expected_revision {
                return Err(AppError::conflict(format!(
                    "draft revision conflict: expected {expected_revision}, found {current}"
                )));
            }
            let next = current + 1;
            sqlx::query(
                "UPDATE drafts SET revision = ?1, body = ?2, updated_at = ?3 WHERE resource_id = ?4",
            )
            .bind(next)
            .bind(&body_str)
            .bind(&now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            next
        }
    };

    if let (Some(name), Some(slug)) = (name, slug) {
        if !name.trim().is_empty() && !slug.trim().is_empty() {
            sqlx::query("UPDATE resources SET name = ?1, slug = ?2, updated_at = ?3 WHERE id = ?4")
                .bind(name)
                .bind(slug)
                .bind(&now)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
    } else {
        sqlx::query("UPDATE resources SET updated_at = ?1 WHERE id = ?2")
            .bind(&now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(new_revision)
}

/// Validate the current draft (or a provided body) without mutating anything.
pub async fn validate_draft(pool: &SqlitePool, id: &str) -> AppResult<ValidationResult> {
    let draft = get(pool, id).await?;
    let kind = ResourceKind::from_str(&draft.kind)
        .ok_or_else(|| AppError::bad_request("unknown resource kind"))?;
    Ok(validate::validate(kind, &draft.body))
}

/// Publish the current draft as a new immutable version.
pub async fn publish(pool: &SqlitePool, id: &str) -> AppResult<PublishResult> {
    let draft = get(pool, id).await?;
    if !draft.has_draft {
        return Err(AppError::bad_request("no unsaved draft to publish"));
    }
    let kind = ResourceKind::from_str(&draft.kind)
        .ok_or_else(|| AppError::bad_request("unknown resource kind"))?;

    // 1. Semantic validation blocks publish on any error.
    let result = validate::validate(kind, &draft.body);
    if result.has_errors() {
        return Err(AppError::unprocessable(
            result
                .issues
                .into_iter()
                .filter(|i| i.severity == Severity::Error)
                .map(|i| FieldError { path: i.path, message: i.message })
                .collect(),
        ));
    }

    // 2. Resolve + pin dependencies; fail on anything unsatisfied.
    let (pinned, published_body) = resolve_dependencies(pool, kind, draft.body.clone()).await?;

    // 3. Canonicalize + hash. serde_json Maps are ordered, so output is stable.
    let canonical = serde_json::to_string(&published_body)?;
    let hash = util::content_hash(&canonical);
    let next_version = next_version(pool, id).await?;
    let version_id = util::new_id("ver");
    let now = util::now_rfc3339();

    // 4. Transactional write of version + pins; consume the draft.
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO resource_versions (id, resource_id, version, schema_version, content_hash, body, created_at) \
         VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6)",
    )
    .bind(&version_id)
    .bind(id)
    .bind(&next_version)
    .bind(&hash)
    .bind(&canonical)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    for dep in &pinned {
        sqlx::query(
            "INSERT OR IGNORE INTO dependency_refs (version_id, dep_resource_id, dep_version) VALUES (?1, ?2, ?3)",
        )
        .bind(&version_id)
        .bind(&dep.id)
        .bind(&dep.version)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query(
        "UPDATE resources SET latest_version = ?1, status = 'published', updated_at = ?2 WHERE id = ?3",
    )
    .bind(&next_version)
    .bind(&now)
    .bind(id)
    .execute(&mut *tx)
    .await?;

    // Consume the draft: publishing captures the pending changes.
    sqlx::query("DELETE FROM drafts WHERE resource_id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;

    Ok(PublishResult {
        version: next_version,
        content_hash: hash,
    })
}

pub async fn clone(pool: &SqlitePool, id: &str) -> AppResult<DraftResource> {
    let src = get(pool, id).await?;
    let kind = ResourceKind::from_str(&src.kind)
        .ok_or_else(|| AppError::bad_request("unknown resource kind"))?;
    let new_name = format!("{} copy", src.name);
    let new = create(pool, kind, &new_name).await?;

    // Carry over the source body, rewriting identity fields.
    let mut body = src.body;
    if let Some(obj) = body.as_object_mut() {
        obj.insert("id".into(), Value::String(new.id.clone()));
        obj.insert("name".into(), Value::String(new.name.clone()));
        obj.insert("slug".into(), Value::String(new.slug.clone()));
    }
    let revision = save_draft(pool, &new.id, new.revision, body.clone()).await?;
    Ok(DraftResource { body, revision, ..new })
}

/// Archive: hide from creation pickers; pinned versions remain resolvable.
pub async fn archive(pool: &SqlitePool, id: &str) -> AppResult<()> {
    let affected = sqlx::query(
        "UPDATE resources SET status = 'archived', updated_at = ?1 WHERE id = ?2 AND workspace_id = ?3",
    )
    .bind(util::now_rfc3339())
    .bind(id)
    .bind(DEFAULT_WORKSPACE_ID)
    .execute(pool)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found(format!("resource {id} not found")));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async fn unique_slug(pool: &SqlitePool, kind: ResourceKind, base: &str) -> AppResult<String> {
    let mut candidate = base.to_string();
    let mut n = 2;
    loop {
        let exists: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM resources WHERE workspace_id = ?1 AND kind = ?2 AND slug = ?3",
        )
        .bind(DEFAULT_WORKSPACE_ID)
        .bind(kind.as_str())
        .bind(&candidate)
        .fetch_optional(pool)
        .await?;
        if exists.is_none() {
            return Ok(candidate);
        }
        candidate = format!("{base}-{n}");
        n += 1;
    }
}

/// Minor-version bump; first publish is 1.0.0.
async fn next_version(pool: &SqlitePool, id: &str) -> AppResult<String> {
    let latest: Option<String> =
        sqlx::query_scalar("SELECT latest_version FROM resources WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .flatten();
    Ok(match latest {
        None => "1.0.0".to_string(),
        Some(v) => bump_minor(&v),
    })
}

fn bump_minor(v: &str) -> String {
    let parts: Vec<u64> = v.split('.').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [major, minor, _patch] => format!("{}.{}.0", major, minor + 1),
        _ => "1.0.0".to_string(),
    }
}

/// Resolve every dependency reference to an existing published version, pin it,
/// and fill resolved versions back into the snapshot body where they were
/// omitted. Returns an unsatisfied-dependency error if anything is missing.
async fn resolve_dependencies(
    pool: &SqlitePool,
    kind: ResourceKind,
    mut body: Value,
) -> AppResult<(Vec<VersionRef>, Value)> {
    let mut pins: Vec<VersionRef> = Vec::new();
    let mut errors: Vec<FieldError> = Vec::new();

    match kind {
        ResourceKind::Agent => {
            // model (version may be omitted → pin latest)
            if let Some(model) = body.get("model").cloned() {
                let profile_id = model.get("profileId").and_then(|v| v.as_str()).unwrap_or("");
                let version = model.get("version").and_then(|v| v.as_str());
                if !profile_id.is_empty() {
                    match resolve_ref(pool, profile_id, version).await? {
                        Some(resolved) => {
                            // write resolved version back into the snapshot
                            if let Some(m) = body.get_mut("model").and_then(|m| m.as_object_mut()) {
                                m.insert("version".into(), Value::String(resolved.clone()));
                            }
                            pins.push(VersionRef { id: profile_id.to_string(), version: resolved });
                        }
                        None => errors.push(FieldError {
                            path: "/model/profileId".into(),
                            message: format!("model '{profile_id}' has no published version to pin"),
                        }),
                    }
                }
            }
            collect_ref_array(pool, &body, "skills", "/skills", &mut pins, &mut errors).await?;
            collect_ref_array(pool, &body, "tools", "/tools", &mut pins, &mut errors).await?;
            collect_ref_array(pool, &body, "mcpServers", "/mcpServers", &mut pins, &mut errors).await?;
            collect_ref_array(pool, &body, "evaluators", "/evaluators", &mut pins, &mut errors).await?;
            if let Some(ctx) = body.get("context") {
                collect_ref_array(pool, ctx, "sources", "/context/sources", &mut pins, &mut errors)
                    .await?;
            }
        }
        ResourceKind::Skill => {
            collect_ref_array(pool, &body, "dependencies", "/dependencies", &mut pins, &mut errors)
                .await?;
        }
        ResourceKind::Workflow => {
            // Pin every agent node to a published version, filling omitted
            // versions with the latest, and reject incompatible edge types.
            for (i, node) in body.get("nodes").and_then(|n| n.as_array()).cloned().unwrap_or_default().iter().enumerate() {
                if node.get("type").and_then(|v| v.as_str()) != Some("agent") {
                    continue;
                }
                let id = node.pointer("/agent/id").and_then(|v| v.as_str()).unwrap_or("");
                let version = node.pointer("/agent/version").and_then(|v| v.as_str());
                if id.is_empty() {
                    continue;
                }
                match resolve_ref(pool, id, version).await? {
                    Some(resolved) => {
                        if let Some(n) = body.get_mut("nodes").and_then(|a| a.as_array_mut()).and_then(|a| a.get_mut(i)) {
                            if let Some(agent) = n.get_mut("agent").and_then(|a| a.as_object_mut()) {
                                agent.insert("version".into(), Value::String(resolved.clone()));
                            }
                        }
                        pins.push(VersionRef { id: id.to_string(), version: resolved });
                    }
                    None => errors.push(FieldError {
                        path: format!("/nodes/{i}/agent"),
                        message: format!("agent '{id}' has no published version to pin"),
                    }),
                }
            }
            // Type-compatibility of mapped edges (needs resolved schemas).
            for e in crate::workflow::schema_check(pool, &body).await {
                errors.push(e);
            }
        }
        // Tools and models are leaves for MVP dependency purposes.
        _ => {}
    }

    if !errors.is_empty() {
        return Err(AppError::unprocessable(errors));
    }
    Ok((pins, body))
}

/// Resolve a ref: if `version` is given, require it to exist; otherwise pin the
/// resource's latest published version. Returns None if nothing is publishable.
async fn resolve_ref(
    pool: &SqlitePool,
    id: &str,
    version: Option<&str>,
) -> AppResult<Option<String>> {
    match version {
        Some(v) => {
            let exists: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM resource_versions WHERE resource_id = ?1 AND version = ?2",
            )
            .bind(id)
            .bind(v)
            .fetch_optional(pool)
            .await?;
            Ok(exists.map(|_| v.to_string()))
        }
        None => {
            let latest: Option<String> =
                sqlx::query_scalar("SELECT latest_version FROM resources WHERE id = ?1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?
                    .flatten();
            Ok(latest)
        }
    }
}

async fn collect_ref_array(
    pool: &SqlitePool,
    container: &Value,
    field: &str,
    base_path: &str,
    pins: &mut Vec<VersionRef>,
    errors: &mut Vec<FieldError>,
) -> AppResult<()> {
    if let Some(Value::Array(items)) = container.get(field) {
        for (i, item) in items.iter().enumerate() {
            let dep_id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let dep_version = item.get("version").and_then(|v| v.as_str());
            if dep_id.is_empty() {
                errors.push(FieldError {
                    path: format!("{base_path}/{i}/id"),
                    message: "reference is missing an id".into(),
                });
                continue;
            }
            match resolve_ref(pool, dep_id, dep_version).await? {
                Some(resolved) => pins.push(VersionRef { id: dep_id.to_string(), version: resolved }),
                None => errors.push(FieldError {
                    path: format!("{base_path}/{i}"),
                    message: format!("'{dep_id}' has no published version to pin"),
                }),
            }
        }
    }
    Ok(())
}
