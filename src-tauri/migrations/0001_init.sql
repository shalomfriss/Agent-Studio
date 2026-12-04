-- Agent Studio storage model (MVP / Milestone 1 subset).
--
-- Drafts are mutable working bodies; resource_versions are immutable published
-- snapshots; dependency_refs pins every transitive reference at publish time.
-- Runs / events / approvals etc. land in a later migration with the runtime.

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS workspaces (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

-- Stable resource identity. One row per logical agent/skill/tool/model/...
CREATE TABLE IF NOT EXISTS resources (
    id              TEXT PRIMARY KEY,
    workspace_id    TEXT NOT NULL REFERENCES workspaces(id),
    kind            TEXT NOT NULL,
    slug            TEXT NOT NULL,
    name            TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'draft',  -- draft | published | archived
    latest_version  TEXT,                           -- null until first publish
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    created_by      TEXT NOT NULL DEFAULT 'local'
);

-- kind + workspace + slug uniqueness and the primary list index.
CREATE UNIQUE INDEX IF NOT EXISTS idx_resources_kind_ws_slug
    ON resources (workspace_id, kind, slug);
CREATE INDEX IF NOT EXISTS idx_resources_kind_status
    ON resources (kind, status, updated_at);

-- Mutable draft body with optimistic-concurrency revision.
CREATE TABLE IF NOT EXISTS drafts (
    resource_id  TEXT PRIMARY KEY REFERENCES resources(id) ON DELETE CASCADE,
    revision     INTEGER NOT NULL DEFAULT 1,
    body         TEXT NOT NULL,           -- JSON
    updated_at   TEXT NOT NULL,
    updated_by   TEXT NOT NULL DEFAULT 'local'
);

-- Immutable published snapshot.
CREATE TABLE IF NOT EXISTS resource_versions (
    id              TEXT PRIMARY KEY,
    resource_id     TEXT NOT NULL REFERENCES resources(id) ON DELETE CASCADE,
    version         TEXT NOT NULL,
    schema_version  INTEGER NOT NULL DEFAULT 1,
    content_hash    TEXT NOT NULL,
    body            TEXT NOT NULL,        -- JSON (canonicalized)
    created_at      TEXT NOT NULL,
    created_by      TEXT NOT NULL DEFAULT 'local'
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_versions_resource_version
    ON resource_versions (resource_id, version);

-- Pinned transitive dependencies captured at publish time.
CREATE TABLE IF NOT EXISTS dependency_refs (
    version_id       TEXT NOT NULL REFERENCES resource_versions(id) ON DELETE CASCADE,
    dep_resource_id  TEXT NOT NULL,
    dep_version      TEXT NOT NULL,
    PRIMARY KEY (version_id, dep_resource_id, dep_version)
);
