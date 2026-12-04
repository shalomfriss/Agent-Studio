-- Runtime storage: runs and their monotonic event streams.
--
-- A run pins an immutable agent snapshot (ephemeral playground runs included),
-- its validated input, budget usage and terminal outcome. run_events is an
-- append-only log with a unique (run_id, seq) so the UI can deduplicate and
-- rehydrate a closed stream (a closed stream is not proof of completion).

CREATE TABLE IF NOT EXISTS runs (
    id             TEXT PRIMARY KEY,
    workspace_id   TEXT NOT NULL,
    agent_id       TEXT,
    agent_version  TEXT,            -- pinned version, or null for ephemeral drafts
    ephemeral      INTEGER NOT NULL DEFAULT 0,
    snapshot       TEXT NOT NULL,   -- JSON: the agent body this run executed
    input          TEXT NOT NULL,   -- JSON
    status         TEXT NOT NULL,   -- queued|running|awaiting_approval|succeeded|failed|canceled|timed_out
    output         TEXT,            -- JSON (final validated output)
    error          TEXT,            -- JSON structured terminal error
    usage          TEXT,            -- JSON budget usage
    created_at     TEXT NOT NULL,
    ended_at       TEXT
);

CREATE INDEX IF NOT EXISTS idx_runs_status ON runs (status, created_at);
CREATE INDEX IF NOT EXISTS idx_runs_agent ON runs (agent_id, created_at);

CREATE TABLE IF NOT EXISTS run_events (
    run_id   TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    seq      INTEGER NOT NULL,
    kind     TEXT NOT NULL,
    payload  TEXT NOT NULL,         -- JSON
    at       TEXT NOT NULL,
    PRIMARY KEY (run_id, seq)
);
