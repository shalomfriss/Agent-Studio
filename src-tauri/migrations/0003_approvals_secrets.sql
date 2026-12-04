-- Milestone 3: approvals and secret references.
--
-- Approvals bind a decision to a specific invocation (run + tool + args hash)
-- with an expiry; a decision cannot be reused if the arguments change. Secret
-- refs record only metadata — values live in the OS keychain, never in the DB.

CREATE TABLE IF NOT EXISTS approvals (
    id          TEXT PRIMARY KEY,
    run_id      TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    tool_id     TEXT NOT NULL,
    operation   TEXT NOT NULL,
    args_hash   TEXT NOT NULL,
    status      TEXT NOT NULL,          -- pending | approved | denied | expired
    reason      TEXT,
    created_at  TEXT NOT NULL,
    decided_at  TEXT,
    expires_at  TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_approvals_run ON approvals (run_id, status);

CREATE TABLE IF NOT EXISTS secret_refs (
    name        TEXT PRIMARY KEY,       -- logical name referenced by manifests
    description TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
