//! Connected model providers.
//!
//! Two kinds:
//!   - **API** (anthropic, openai): connect with an API key stored in the OS
//!     keychain.
//!   - **CLI** (claude-cli, codex-cli): use a locally-installed, already-signed-in
//!     CLI (`claude`, `codex`). No key — the CLI handles its own auth.
//!
//! Connecting a provider auto-publishes a model profile agents can reference.
//! Marking one default routes every run through it, overriding the offline fake
//! adapter. Consumer chat subscriptions are reachable *only* through their
//! official CLI this way, never by unofficial API use.

use crate::contracts::{ModelParams, ResourceKind};
use crate::error::{AppError, AppResult};
use crate::registry;
use crate::runtime::providers::{binary_available, cli_binary, test_connection, ResolvedModel};
use crate::secrets;
use crate::util;
use serde::Serialize;
use serde_json::json;
use sqlx::{Row, SqlitePool};

pub const API_PROVIDERS: &[&str] = &["anthropic", "openai", "litellm"];
pub const CLI_PROVIDERS: &[&str] = &["claude-cli", "codex-cli"];

fn is_cli(p: &str) -> bool {
    CLI_PROVIDERS.contains(&p)
}
/// LiteLLM is OpenAI-compatible but reaches any backend via a proxy/gateway URL
/// and may be keyless, so it gets a few special cases below.
fn is_litellm(p: &str) -> bool {
    p == "litellm"
}
fn is_supported(p: &str) -> bool {
    API_PROVIDERS.contains(&p) || CLI_PROVIDERS.contains(&p)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConnection {
    pub provider: String,
    pub kind: String, // "api" | "cli"
    pub model_id: String,
    /// OpenAI-compatible base URL (litellm only; None elsewhere).
    pub api_base: Option<String>,
    pub has_key: bool,   // API: key stored
    pub available: bool, // API: key present; CLI: binary detected; litellm: connected
    pub is_default: bool,
    pub model_profile_id: Option<String>,
}

/// The default connected provider, resolved for the run loop.
#[derive(Debug, Clone)]
pub struct DefaultModel {
    pub provider: String,
    pub model_id: String,
    pub secret_name: String, // empty for CLI / keyless providers
    pub api_base: Option<String>,
    pub params: ModelParams,
}

fn secret_name(provider: &str) -> String {
    format!("provider.{provider}.key")
}

fn display_name(provider: &str, model_id: &str) -> String {
    let label = match provider {
        "anthropic" => "Claude",
        "openai" => "OpenAI",
        "litellm" => "LiteLLM",
        "claude-cli" => "Claude Code CLI",
        "codex-cli" => "Codex CLI",
        other => other,
    };
    if model_id.is_empty() {
        label.to_string()
    } else {
        format!("{label} ({model_id})")
    }
}

fn default_model_id(provider: &str) -> &'static str {
    match provider {
        "anthropic" => "claude-opus-4-8",
        "openai" => "gpt-4o",
        // litellm: the user names a LiteLLM model string; CLI: the CLI's default.
        _ => "",
    }
}

/// Default OpenAI-compatible base URL for a provider (litellm only).
fn default_api_base(provider: &str) -> &'static str {
    match provider {
        "litellm" => "http://localhost:4000",
        _ => "",
    }
}

fn available(provider: &str, secret: &str) -> bool {
    if is_cli(provider) {
        binary_available(cli_binary(provider))
    } else if is_litellm(provider) {
        // A LiteLLM gateway's reachability is only known at call time; treat a
        // connected litellm provider as available (a key is optional).
        true
    } else {
        secrets::get_secret_value(secret).is_some()
    }
}

pub async fn list(pool: &SqlitePool) -> AppResult<Vec<ProviderConnection>> {
    let rows = sqlx::query(
        "SELECT provider, model_id, secret_name, api_base, model_profile_id, is_default FROM provider_connections",
    )
    .fetch_all(pool)
    .await?;

    let mut out = Vec::new();
    for provider in API_PROVIDERS.iter().chain(CLI_PROVIDERS.iter()) {
        let row = rows.iter().find(|r| r.get::<String, _>("provider") == *provider);
        let kind = if is_cli(provider) { "cli" } else { "api" };
        match row {
            Some(r) => {
                let secret: String = r.get("secret_name");
                out.push(ProviderConnection {
                    provider: provider.to_string(),
                    kind: kind.to_string(),
                    model_id: r.get("model_id"),
                    api_base: r.get("api_base"),
                    has_key: !is_cli(provider) && secrets::get_secret_value(&secret).is_some(),
                    available: available(provider, &secret),
                    is_default: r.get::<i64, _>("is_default") != 0,
                    model_profile_id: r.get("model_profile_id"),
                });
            }
            None => out.push(ProviderConnection {
                provider: provider.to_string(),
                kind: kind.to_string(),
                model_id: default_model_id(provider).to_string(),
                api_base: if is_litellm(provider) { Some(default_api_base(provider).to_string()) } else { None },
                has_key: false,
                available: is_cli(provider) && binary_available(cli_binary(provider)),
                is_default: false,
                model_profile_id: None,
            }),
        }
    }
    Ok(out)
}

/// Connect a provider: for API store the key; for CLI just enable it. Both
/// (re)publish a model profile and record the connection.
pub async fn connect(
    pool: &SqlitePool,
    provider: &str,
    api_key: &str,
    model_id: &str,
    api_base: Option<&str>,
) -> AppResult<()> {
    if !is_supported(provider) {
        return Err(AppError::bad_request(format!("provider '{provider}' is not supported")));
    }
    let cli = is_cli(provider);
    let litellm = is_litellm(provider);
    let model_id = if model_id.trim().is_empty() { default_model_id(provider) } else { model_id.trim() };

    if litellm && model_id.is_empty() {
        return Err(AppError::bad_request(
            "a LiteLLM model string is required, e.g. anthropic/claude-opus-4-8",
        ));
    }
    let api_base = api_base
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| litellm.then(|| default_api_base(provider).to_string()));

    let secret = if cli {
        if !binary_available(cli_binary(provider)) {
            return Err(AppError::bad_request(format!(
                "the '{}' CLI was not found on PATH — install it and sign in first",
                cli_binary(provider)
            )));
        }
        String::new() // CLI providers hold no key
    } else if litellm {
        // LiteLLM gateways may be keyless; store a key only if one was supplied.
        if api_key.trim().is_empty() {
            String::new()
        } else {
            let name = secret_name(provider);
            secrets::set_secret(pool, &name, api_key.trim(), Some("LiteLLM gateway key")).await?;
            name
        }
    } else {
        if api_key.trim().is_empty() {
            return Err(AppError::bad_request("API key is required"));
        }
        let name = secret_name(provider);
        secrets::set_secret(pool, &name, api_key.trim(), Some(&format!("{provider} API key"))).await?;
        name
    };

    let existing: Option<String> =
        sqlx::query_scalar("SELECT model_profile_id FROM provider_connections WHERE provider = ?1")
            .bind(provider)
            .fetch_optional(pool)
            .await?
            .flatten();

    let credential = if secret.is_empty() { None } else { Some(secret.as_str()) };
    let profile_id = upsert_profile(pool, existing, provider, model_id, credential, api_base.as_deref()).await?;

    let now = util::now_rfc3339();
    sqlx::query(
        "INSERT INTO provider_connections (provider, model_id, secret_name, api_base, model_profile_id, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) \
         ON CONFLICT(provider) DO UPDATE SET model_id = excluded.model_id, secret_name = excluded.secret_name, \
           api_base = excluded.api_base, model_profile_id = excluded.model_profile_id, updated_at = excluded.updated_at",
    )
    .bind(provider)
    .bind(model_id)
    .bind(&secret)
    .bind(&api_base)
    .bind(&profile_id)
    .bind(&now)
    .execute(pool)
    .await?;

    let any_default: Option<i64> = sqlx::query_scalar("SELECT 1 FROM provider_connections WHERE is_default = 1")
        .fetch_optional(pool)
        .await?;
    if any_default.is_none() {
        set_default(pool, provider).await?;
    }
    Ok(())
}

async fn upsert_profile(
    pool: &SqlitePool,
    existing: Option<String>,
    provider: &str,
    model_id: &str,
    credential: Option<&str>,
    api_base: Option<&str>,
) -> AppResult<String> {
    let cli = is_cli(provider);
    let litellm = is_litellm(provider);
    let description = if cli {
        format!("Local {} CLI (uses its own login).", cli_binary(provider))
    } else if litellm {
        format!("LiteLLM gateway at {}.", api_base.unwrap_or(default_api_base(provider)))
    } else {
        format!("Connected {provider} account.")
    };
    let body = json!({
        "name": display_name(provider, model_id),
        "description": description,
        "provider": provider,
        "modelId": model_id,
        "endpointRef": null,
        "credentialRef": credential,
        "apiBase": api_base,
        "capabilities": { "tools": !cli, "structuredOutput": true, "streaming": !cli, "reasoning": false },
        "contextLimit": 200000,
        "defaultTemperature": null
    });

    let id = match existing {
        Some(id) if registry::get(pool, &id).await.is_ok() => id,
        _ => registry::create(pool, ResourceKind::Model, &display_name(provider, model_id)).await?.id,
    };

    let current = registry::get(pool, &id).await?;
    let mut merged = current.body.clone();
    if let Some(obj) = merged.as_object_mut() {
        for (k, v) in body.as_object().unwrap() {
            obj.insert(k.clone(), v.clone());
        }
    }
    registry::save_draft(pool, &id, current.revision, merged).await?;
    registry::publish(pool, &id).await?;
    Ok(id)
}

pub async fn disconnect(pool: &SqlitePool, provider: &str) -> AppResult<()> {
    if !is_cli(provider) {
        secrets::delete_secret(pool, &secret_name(provider)).await?;
    }
    sqlx::query("DELETE FROM provider_connections WHERE provider = ?1")
        .bind(provider)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_default(pool: &SqlitePool, provider: &str) -> AppResult<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE provider_connections SET is_default = 0").execute(&mut *tx).await?;
    sqlx::query("UPDATE provider_connections SET is_default = 1 WHERE provider = ?1")
        .bind(provider)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Clear the default provider so runs use the offline fake adapter again.
pub async fn clear_default(pool: &SqlitePool) -> AppResult<()> {
    sqlx::query("UPDATE provider_connections SET is_default = 0").execute(pool).await?;
    Ok(())
}

/// The default connected provider, if it is actually usable (key present for
/// API, binary detected for CLI).
pub async fn default_connection(pool: &SqlitePool) -> Option<DefaultModel> {
    let row = sqlx::query(
        "SELECT provider, model_id, secret_name, api_base FROM provider_connections WHERE is_default = 1 LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()?;
    let provider: String = row.get("provider");
    let secret: String = row.get("secret_name");
    if !available(&provider, &secret) {
        return None; // default set but unusable → fall back to offline
    }
    Some(DefaultModel {
        provider,
        model_id: row.get("model_id"),
        secret_name: secret,
        api_base: row.get("api_base"),
        // Connected providers use provider defaults; the full parameter surface
        // is a model-profile feature (set in the Model editor).
        params: ModelParams::default(),
    })
}

pub async fn test(pool: &SqlitePool, provider: &str) -> AppResult<String> {
    let row = sqlx::query("SELECT model_id, secret_name, api_base FROM provider_connections WHERE provider = ?1")
        .bind(provider)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::bad_request("provider is not connected"))?;
    let model_id: String = row.get("model_id");
    let secret: String = row.get("secret_name");
    let credential_ref = if secret.is_empty() { None } else { Some(secret) };
    let model = ResolvedModel {
        provider: provider.to_string(),
        model_id,
        credential_ref,
        api_base: row.get("api_base"),
        params: ModelParams::default(),
    };
    test_connection(&model).await
}
