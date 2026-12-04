-- Connected model providers (API accounts). Keys live in the OS keychain; this
-- table holds only the model id, the keychain secret name, the auto-generated
-- model profile, and which provider is the workspace default.

CREATE TABLE IF NOT EXISTS provider_connections (
    provider          TEXT PRIMARY KEY,      -- 'anthropic' | 'openai'
    model_id          TEXT NOT NULL,         -- default model identifier
    secret_name       TEXT NOT NULL,         -- keychain secret holding the API key
    model_profile_id  TEXT,                  -- auto-created model profile resource
    is_default        INTEGER NOT NULL DEFAULT 0,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);
