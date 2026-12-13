//! Agent Studio — Rust control plane + (future) execution harness.
//!
//! Milestone 1 wires the registry (resource CRUD, drafts, validation, publish,
//! versioning) to the UI over Tauri IPC. Later milestones add the run loop,
//! model/tool adapters and the workflow scheduler behind the same state.

pub mod artifacts;
pub mod commands;
pub mod contracts;
pub mod db;
pub mod error;
pub mod export;
pub mod policy;
pub mod provider_connections;
pub mod registry;
pub mod runtime;
pub mod schema;
pub mod secrets;
pub mod seed;
pub mod util;
pub mod workflow;

use runtime::approvals::ApprovalRegistry;
use runtime::RunControl;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tauri::Manager;

/// Cancellation handles for in-flight runs, keyed by run id. Entries are removed
/// when a run settles (see `commands::spawn_run`) so the map does not grow
/// unbounded.
pub type RunRegistry = Arc<Mutex<HashMap<String, Arc<RunControl>>>>;

/// Shared application state injected into every command.
pub struct AppState {
    pub pool: SqlitePool,
    pub runs: RunRegistry,
    /// Pending human-approval waiters.
    pub approvals: Arc<ApprovalRegistry>,
}

impl AppState {
    fn new(pool: SqlitePool) -> Self {
        AppState {
            pool,
            runs: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(ApprovalRegistry::new()),
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::path::PathBuf::from("."));
            let db_path = data_dir.join("agent-studio.db");

            let pool = tauri::async_runtime::block_on(async {
                let pool = db::init_pool(&db_path).await?;
                seed::seed_if_empty(&pool).await?;
                Ok::<_, error::AppError>(pool)
            })
            .expect("failed to initialize database");

            app.manage(AppState::new(pool));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_resources,
            commands::get_resource,
            commands::create_resource,
            commands::save_draft,
            commands::validate_resource,
            commands::publish_resource,
            commands::clone_resource,
            commands::archive_resource,
            commands::resource_dependents,
            commands::delete_resource,
            commands::resource_health,
            commands::list_versions,
            commands::start_run,
            commands::get_run,
            commands::list_run_events,
            commands::cancel_run,
            commands::list_runs,
            commands::replay_run,
            commands::list_approvals,
            commands::decide_approval,
            commands::list_secrets,
            commands::set_secret,
            commands::delete_secret,
            commands::list_child_runs,
            commands::validate_workflow,
            commands::start_workflow,
            commands::test_model_connection,
            commands::list_providers,
            commands::connect_provider,
            commands::disconnect_provider,
            commands::set_default_provider,
            commands::clear_default_provider,
            commands::test_provider,
            commands::export_resource,
            commands::save_text_file,
            commands::create_artifact,
            commands::get_artifact_text,
            commands::delete_artifact,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Agent Studio");
}
