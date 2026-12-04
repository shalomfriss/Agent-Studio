-- Milestone 4: workflow runs reuse the runs table with a kind discriminator.
-- Agent runs spawned by a workflow node link back via parent_run_id so the UI
-- can open per-node traces.

ALTER TABLE runs ADD COLUMN kind TEXT NOT NULL DEFAULT 'agent';     -- agent | workflow
ALTER TABLE runs ADD COLUMN parent_run_id TEXT;                     -- child agent runs
ALTER TABLE runs ADD COLUMN node_id TEXT;                           -- originating workflow node

CREATE INDEX IF NOT EXISTS idx_runs_parent ON runs (parent_run_id);
