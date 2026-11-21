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

-- Include multilingual titles in the existing FTS index.
CREATE VIEW searchable_tracks AS
SELECT t.rowid,t.youtube_id,
    t.title || ' ' || coalesce((SELECT group_concat(json_extract(value,'$.name'),' ')
        FROM json_each(t.json,'$.metadata.titles')),'') AS title,
    t.artist, t.album
FROM tracks t;
CREATE TRIGGER IF NOT EXISTS tracks_insert AFTER INSERT ON tracks BEGIN
    INSERT INTO search(rowid,youtube_id,title,artist,album)
    SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks WHERE rowid=NEW.rowid;
END;
CREATE TRIGGER IF NOT EXISTS tracks_update AFTER UPDATE OF json,title,artist,album ON tracks
WHEN OLD.title IS NOT NEW.title OR OLD.artist IS NOT NEW.artist OR OLD.album IS NOT NEW.album
     OR json_extract(OLD.json,'$.metadata.titles') IS NOT json_extract(NEW.json,'$.metadata.titles')
BEGIN
    DELETE FROM search WHERE rowid=OLD.rowid;
    INSERT INTO search(rowid,youtube_id,title,artist,album)
    SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks WHERE rowid=NEW.rowid;
END;
