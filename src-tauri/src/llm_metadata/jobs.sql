CREATE TABLE IF NOT EXISTS metadata_jobs (
    youtube_id TEXT PRIMARY KEY REFERENCES tracks(youtube_id) ON DELETE CASCADE,
    token TEXT NOT NULL,
    created INTEGER NOT NULL,
    manual INTEGER NOT NULL DEFAULT 0,
    replace_edits INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'queued',
    due INTEGER NOT NULL DEFAULT 0,
    attempt INTEGER NOT NULL DEFAULT 0,
    proposal TEXT,
    error TEXT
);
CREATE INDEX IF NOT EXISTS metadata_jobs_ready ON metadata_jobs(status,manual DESC,due,created,youtube_id);

CREATE TABLE IF NOT EXISTS metadata_usage (
    id INTEGER PRIMARY KEY,
    youtube_id TEXT NOT NULL,
    title TEXT NOT NULL,
    model TEXT NOT NULL,
    provider TEXT NOT NULL,
    created INTEGER NOT NULL,
    status TEXT NOT NULL,
    prompt_tokens INTEGER NOT NULL,
    completion_tokens INTEGER NOT NULL,
    cached_tokens INTEGER NOT NULL,
    cost REAL
);
CREATE INDEX IF NOT EXISTS metadata_usage_track ON metadata_usage(youtube_id,id DESC);
