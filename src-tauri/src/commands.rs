//! Tauri command handlers (the IPC control plane).
//!
//! These are the registry's public surface to the UI. Each returns
//! `Result<T, AppError>`; `AppError` serializes to the shared error contract so
//! the frontend can render field errors and actionable messages uniformly.

use crate::contracts::{ResourceKind, ResourceStatus};
use crate::error::{AppError, AppResult};
use crate::registry::{
    self, DraftResource, PublishResult, ResourceSummary, ValidationResult, VersionInfo,
};
use crate::runtime::approvals::{self, ApprovalDecision, ApprovalRow};
use crate::runtime::events::EventEmitter;
use crate::runtime::store::{self, RunDetail, RunEventDto, RunSummary};
use crate::runtime::{self, RunControl, RunDeps, RunParams};
use crate::secrets::{self, SecretRef};
use crate::util;
use crate::AppState;
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

fn parse_kind(kind: &str) -> AppResult<ResourceKind> {
    ResourceKind::from_str(kind).ok_or_else(|| AppError::bad_request(format!("unknown kind '{kind}'")))
}

#[tauri::command]
pub async fn list_resources(
    state: State<'_, AppState>,
    kind: Option<String>,
    query: Option<String>,
    status: Option<String>,
) -> AppResult<Vec<ResourceSummary>> {
    let kind = match kind {
        Some(k) => Some(parse_kind(&k)?),
        None => None,
    };
    let status = status.map(|s| ResourceStatus::from_str(&s));
    registry::list(&state.pool, kind, query, status).await
}

#[tauri::command]
pub async fn get_resource(state: State<'_, AppState>, id: String) -> AppResult<DraftResource> {
    registry::get(&state.pool, &id).await
}

#[tauri::command]
pub async fn create_resource(
    state: State<'_, AppState>,
    kind: String,
    name: String,
) -> AppResult<DraftResource> {
    let kind = parse_kind(&kind)?;
    registry::create(&state.pool, kind, &name).await
}

#[tauri::command]
pub async fn save_draft(
    state: State<'_, AppState>,
    id: String,
    revision: i64,
    body: Value,
) -> AppResult<SaveResult> {
    let revision = registry::save_draft(&state.pool, &id, revision, body).await?;
    Ok(SaveResult { revision })
}

#[derive(serde::Serialize)]
pub struct SaveResult {
    pub revision: i64,
}

#[tauri::command]
pub async fn validate_resource(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<ValidationResult> {
    registry::validate_draft(&state.pool, &id).await
}

#[tauri::command]
pub async fn publish_resource(state: State<'_, AppState>, id: String) -> AppResult<PublishResult> {
    ensure_healthy(&state, &id, "resource").await?;
    registry::publish(&state.pool, &id).await
}

#[tauri::command]
pub async fn clone_resource(state: State<'_, AppState>, id: String) -> AppResult<DraftResource> {
    registry::clone(&state.pool, &id).await
}

#[tauri::command]
pub async fn archive_resource(state: State<'_, AppState>, id: String) -> AppResult<()> {
    registry::archive(&state.pool, &id).await
}

/// Resources whose current body references `id` — shown as a warning before a
/// delete so the user knows what will become disabled.
#[tauri::command]
pub async fn resource_dependents(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<Vec<ResourceSummary>> {
    registry::dependents(&state.pool, &id).await
}

/// Hard-delete a resource. Dependents are not deleted; they become disabled
/// (broken) until the user removes or re-adds the missing reference.
#[tauri::command]
pub async fn delete_resource(state: State<'_, AppState>, id: String) -> AppResult<()> {
    registry::delete(&state.pool, &id).await
}

/// Health of a resource (its dangling references), used to disable broken items.
#[tauri::command]
pub async fn resource_health(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<registry::HealthReport> {
    registry::health(&state.pool, &id).await
}

#[tauri::command]
pub async fn list_versions(state: State<'_, AppState>, id: String) -> AppResult<Vec<VersionInfo>> {
    registry::list_versions(&state.pool, &id).await
}

// ---------------------------------------------------------------------------
// Runtime (Milestone 2)
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRunResult {
    pub run_id: String,
}

/// Forwards persisted run events to the webview over the Tauri event bus.
struct TauriEmitter {
    app: AppHandle,
}

impl EventEmitter for TauriEmitter {
    fn emit(&self, run_id: &str, event: &RunEventDto) {
        let _ = self.app.emit("run-event", serde_json::json!({ "runId": run_id, "event": event }));
    }
}

/// Launch a run for an agent. Runs the current body (draft = ephemeral
/// playground snapshot, else the pinned published version). Returns immediately
/// with a run id; progress streams as `run-event`s.
#[tauri::command]
pub async fn start_run(
    app: AppHandle,
    state: State<'_, AppState>,
    agent_id: String,
    input: Value,
) -> AppResult<StartRunResult> {
    let draft = registry::get(&state.pool, &agent_id).await?;
    if draft.kind != "agent" {
        return Err(AppError::bad_request("only agents can be run"));
    }
    ensure_healthy(&state, &agent_id, "agent").await?;
    let ephemeral = draft.has_draft;
    let agent_version = draft.latest_version.clone();
    spawn_run(app, state, Some(agent_id), agent_version, ephemeral, draft.body, input).await
}

/// Block running/publishing a resource that references a deleted resource.
async fn ensure_healthy(state: &State<'_, AppState>, id: &str, label: &str) -> AppResult<()> {
    let report = registry::health(&state.pool, id).await?;
    if !report.ok {
        let list = report
            .missing
            .iter()
            .map(|m| format!("{} '{}'", m.rel, m.id))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(AppError::unprocessable(vec![crate::error::FieldError {
            path: report.missing.first().map(|m| m.path.clone()).unwrap_or_else(|| "/".into()),
            message: format!(
                "this {label} is disabled: it references deleted {list}. Remove the missing reference or re-add it, then try again."
            ),
        }]));
    }
    Ok(())
}

/// Replay a prior run as a NEW run, pinning the original agent snapshot.
#[tauri::command]
pub async fn replay_run(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
) -> AppResult<StartRunResult> {
    let original = store::get_run(&state.pool, &run_id).await?;
    // Re-run the exact original snapshot (pins the original versions).
    let snapshot_body = fetch_run_snapshot(&state.pool, &run_id).await?;
    spawn_run(
        app,
        state,
        original.agent_id,
        original.agent_version,
        false,
        snapshot_body,
        original.input,
    )
    .await
}

async fn fetch_run_snapshot(pool: &sqlx::SqlitePool, run_id: &str) -> AppResult<Value> {
    let snap: Option<String> = sqlx::query_scalar("SELECT snapshot FROM runs WHERE id = ?1")
        .bind(run_id)
        .fetch_optional(pool)
        .await?;
    let snap = snap.ok_or_else(|| AppError::not_found("run not found"))?;
    Ok(serde_json::from_str(&snap)?)
}

async fn spawn_run(
    app: AppHandle,
    state: State<'_, AppState>,
    agent_id: Option<String>,
    agent_version: Option<String>,
    ephemeral: bool,
    snapshot: Value,
    input: Value,
) -> AppResult<StartRunResult> {
    let run_id = util::new_id("run");
    let usage = runtime::initial_usage(&snapshot);
    let now = util::now_rfc3339();
    store::create_run(
        &state.pool,
        &run_id,
        agent_id.as_deref(),
        agent_version.as_deref(),
        ephemeral,
        &snapshot,
        &input,
        &usage,
        &now,
    )
    .await?;

    let control = Arc::new(RunControl::new());
    state
        .runs
        .lock()
        .map_err(|_| AppError::internal("run registry poisoned"))?
        .insert(run_id.clone(), control.clone());

    let emitter = Arc::new(TauriEmitter { app });
    let pool = state.pool.clone();
    // Secret values drive trace redaction; approval registry drives suspend/resume.
    let secret_values = secrets::all_secret_values(&state.pool).await;
    let deps = RunDeps { approvals: state.approvals.clone(), secret_values };
    let params = RunParams {
        run_id: run_id.clone(),
        agent_id,
        agent_version,
        ephemeral,
        snapshot,
        input,
    };
    let registry = state.runs.clone();
    let cleanup_id = run_id.clone();
    tauri::async_runtime::spawn(async move {
        runtime::execute_run(pool, params, control, Some(emitter), deps).await;
        // Drop the cancellation handle once the run settles.
        if let Ok(mut map) = registry.lock() {
            map.remove(&cleanup_id);
        }
    });

    Ok(StartRunResult { run_id })
}

#[tauri::command]
pub async fn get_run(state: State<'_, AppState>, run_id: String) -> AppResult<RunDetail> {
    store::get_run(&state.pool, &run_id).await
}

#[tauri::command]
pub async fn list_run_events(
    state: State<'_, AppState>,
    run_id: String,
    after_seq: Option<i64>,
) -> AppResult<Vec<RunEventDto>> {
    store::list_run_events(&state.pool, &run_id, after_seq.unwrap_or(0)).await
}

#[tauri::command]
pub async fn list_runs(
    state: State<'_, AppState>,
    agent_id: Option<String>,
    kind: Option<String>,
) -> AppResult<Vec<RunSummary>> {
    store::list_runs(&state.pool, agent_id.as_deref(), kind.as_deref()).await
}

#[tauri::command]
pub async fn list_child_runs(
    state: State<'_, AppState>,
    run_id: String,
) -> AppResult<Vec<RunSummary>> {
    store::list_child_runs(&state.pool, &run_id).await
}

// ---- Workflows (Milestone 4) ----

#[tauri::command]
pub async fn validate_workflow(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<crate::registry::ValidationResult> {
    let draft = registry::get(&state.pool, &id).await?;
    let (_, mut result) = crate::workflow::compile::compile(&draft.body);
    // Add schema-aware type checks (needs resolved agent schemas).
    for fe in crate::workflow::schema_check(&state.pool, &draft.body).await {
        result.issues.push(crate::registry::Issue {
            path: fe.path,
            message: fe.message,
            severity: crate::registry::Severity::Error,
        });
        result.ok = false;
    }
    Ok(result)
}

/// Launch a workflow run. Runs the current body (draft = ephemeral, else pinned
/// published). Returns the workflow run id; node + child events stream live.
#[tauri::command]
pub async fn start_workflow(
    app: AppHandle,
    state: State<'_, AppState>,
    workflow_id: String,
    input: Value,
) -> AppResult<StartRunResult> {
    let draft = registry::get(&state.pool, &workflow_id).await?;
    if draft.kind != "workflow" {
        return Err(AppError::bad_request("not a workflow"));
    }
    ensure_healthy(&state, &workflow_id, "workflow").await?;

    let run_id = util::new_id("wf");
    let now = util::now_rfc3339();
    let empty = runtime::initial_usage(&serde_json::json!({}));
    store::create_run(
        &state.pool,
        &run_id,
        Some(&workflow_id),
        draft.latest_version.as_deref(),
        draft.has_draft,
        &draft.body,
        &input,
        &empty,
        &now,
    )
    .await?;
    store::mark_run_lineage(&state.pool, &run_id, "workflow", None, None).await?;

    let control = Arc::new(RunControl::new());
    state
        .runs
        .lock()
        .map_err(|_| AppError::internal("run registry poisoned"))?
        .insert(run_id.clone(), control.clone());

    let emitter = Arc::new(TauriEmitter { app });
    let pool = state.pool.clone();
    let approvals = state.approvals.clone();
    let secret_values = secrets::all_secret_values(&state.pool).await;
    let params = crate::workflow::engine::WorkflowParams {
        run_id: run_id.clone(),
        workflow_id: Some(workflow_id),
        workflow_version: draft.latest_version,
        snapshot: draft.body,
        input,
    };
    let registry = state.runs.clone();
    let cleanup_id = run_id.clone();
    tauri::async_runtime::spawn(async move {
        crate::workflow::engine::execute_workflow(pool, params, control, Some(emitter), approvals, secret_values).await;
        if let Ok(mut map) = registry.lock() {
            map.remove(&cleanup_id);
        }
    });

    Ok(StartRunResult { run_id })
}

/// Request cancellation. Idempotent: returns ok whether or not the run is live.
#[tauri::command]
pub async fn cancel_run(state: State<'_, AppState>, run_id: String) -> AppResult<()> {
    if let Some(control) = state
        .runs
        .lock()
        .map_err(|_| AppError::internal("run registry poisoned"))?
        .get(&run_id)
    {
        control.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn list_approvals(
    state: State<'_, AppState>,
    run_id: String,
) -> AppResult<Vec<ApprovalRow>> {
    approvals::list_for_run(&state.pool, &run_id).await
}

/// Approve or deny a pending approval. Bound to the pending invocation; a stale
/// or already-settled approval returns a controlled conflict.
#[tauri::command]
pub async fn decide_approval(
    state: State<'_, AppState>,
    approval_id: String,
    approve: bool,
    reason: Option<String>,
) -> AppResult<()> {
    if !approvals::approval_exists(&state.pool, &approval_id).await? {
        return Err(AppError::not_found("approval not found"));
    }
    // Reject decisions on approvals that already settled (prevents reuse).
    let pending = approvals::pending_args_hash(&state.pool, &approval_id).await?;
    approvals::ensure_not_stale(pending)?;

    let decision = if approve {
        ApprovalDecision::Approve
    } else {
        ApprovalDecision::Deny { reason }
    };
    if !state.approvals.resolve(&approval_id, decision) {
        return Err(AppError::conflict("approval is no longer awaiting a decision"));
    }
    Ok(())
}

// ---- Secrets (Milestone 3) ----

#[tauri::command]
pub async fn list_secrets(state: State<'_, AppState>) -> AppResult<Vec<SecretRef>> {
    secrets::list_secrets(&state.pool).await
}

#[tauri::command]
pub async fn set_secret(
    state: State<'_, AppState>,
    name: String,
    value: String,
    description: Option<String>,
) -> AppResult<()> {
    secrets::set_secret(&state.pool, &name, &value, description.as_deref()).await
}

#[tauri::command]
pub async fn delete_secret(state: State<'_, AppState>, name: String) -> AppResult<()> {
    secrets::delete_secret(&state.pool, &name).await
}

// ---- Artifacts (skill resource files) ----

/// Generate an export artifact (code/markdown/json) for a skill or agent.
#[tauri::command]
pub async fn export_resource(
    state: State<'_, AppState>,
    id: String,
    format: String,
) -> AppResult<crate::export::ExportResult> {
    crate::export::export(&state.pool, &id, &format).await
}

/// Write text to a user-chosen absolute path (the save-file dialog supplies it).
#[tauri::command]
pub async fn save_text_file(path: String, content: String) -> AppResult<()> {
    if path.trim().is_empty() {
        return Err(AppError::bad_request("no path provided"));
    }
    std::fs::write(&path, content).map_err(|e| AppError::internal(format!("could not write {path}: {e}")))
}

#[tauri::command]
pub async fn create_artifact(
    state: State<'_, AppState>,
    name: String,
    mime_type: String,
    content: Vec<u8>,
) -> AppResult<crate::artifacts::ArtifactMeta> {
    crate::artifacts::create(&state.pool, &name, &mime_type, content).await
}

#[tauri::command]
pub async fn get_artifact_text(state: State<'_, AppState>, id: String) -> AppResult<String> {
    crate::artifacts::text(&state.pool, &id).await
}

#[tauri::command]
pub async fn delete_artifact(state: State<'_, AppState>, id: String) -> AppResult<()> {
    crate::artifacts::delete(&state.pool, &id).await
}

// ---- Provider connections (API accounts) ----

#[tauri::command]
pub async fn list_providers(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::provider_connections::ProviderConnection>> {
    crate::provider_connections::list(&state.pool).await
}

#[tauri::command]
pub async fn connect_provider(
    state: State<'_, AppState>,
    provider: String,
    api_key: String,
    model_id: String,
    api_base: Option<String>,
) -> AppResult<()> {
    crate::provider_connections::connect(&state.pool, &provider, &api_key, &model_id, api_base.as_deref()).await
}

#[tauri::command]
pub async fn disconnect_provider(state: State<'_, AppState>, provider: String) -> AppResult<()> {
    crate::provider_connections::disconnect(&state.pool, &provider).await
}

#[tauri::command]
pub async fn set_default_provider(state: State<'_, AppState>, provider: String) -> AppResult<()> {
    crate::provider_connections::set_default(&state.pool, &provider).await
}

#[tauri::command]
pub async fn clear_default_provider(state: State<'_, AppState>) -> AppResult<()> {
    crate::provider_connections::clear_default(&state.pool).await
}

#[tauri::command]
pub async fn test_provider(state: State<'_, AppState>, provider: String) -> AppResult<String> {
    crate::provider_connections::test(&state.pool, &provider).await
}

/// Do a minimal, credential-gated round-trip to confirm a model profile's
/// provider + key work. The fake provider always succeeds.
#[tauri::command]
pub async fn test_model_connection(state: State<'_, AppState>, id: String) -> AppResult<String> {
    use crate::runtime::providers::{test_connection, ResolvedModel};
    let draft = registry::get(&state.pool, &id).await?;
    if draft.kind != "model" {
        return Err(AppError::bad_request("not a model profile"));
    }
    let b = &draft.body;
    let model = ResolvedModel {
        provider: b.get("provider").and_then(|v| v.as_str()).unwrap_or("fake").to_string(),
        model_id: b.get("modelId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        credential_ref: b.get("credentialRef").and_then(|v| v.as_str()).map(str::to_string),
        api_base: b.get("apiBase").and_then(|v| v.as_str()).map(str::to_string),
        params: crate::contracts::ModelParams::from_body(b),
    };
    test_connection(&model).await
}
