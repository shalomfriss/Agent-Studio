-- Binary artifacts stored outside prompt state (spec §6 "Attachments"):
-- id, MIME type, size, content hash and provenance. Skill resources reference
-- these by id. Content is kept as a BLOB for a self-contained local app.

CREATE TABLE IF NOT EXISTS artifacts (
    id            TEXT PRIMARY KEY,
    workspace_id  TEXT NOT NULL,
    name          TEXT NOT NULL,
    mime_type     TEXT NOT NULL,
    size          INTEGER NOT NULL,
    content_hash  TEXT NOT NULL,
    provenance    TEXT NOT NULL DEFAULT 'upload',
    content       BLOB NOT NULL,
    created_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_artifacts_ws ON artifacts (workspace_id, created_at);
