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
CREATE INDEX IF NOT EXISTS metadata_track_members ON tracks(youtube_id) WHERE in_library=1;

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
    cost REAL,
    tavily_credits INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS metadata_usage_track ON metadata_usage(youtube_id,id DESC);

CREATE TRIGGER IF NOT EXISTS metadata_member_insert AFTER INSERT ON tracks
WHEN NEW.in_library=1 AND json_extract(NEW.json,'$.metadata.ai.extractionId') IS NULL
AND EXISTS(SELECT 1 FROM settings WHERE key='metadata_auto')
BEGIN
    INSERT OR IGNORE INTO metadata_jobs(youtube_id,token,created)
    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000);
END;
CREATE TRIGGER IF NOT EXISTS metadata_member_update AFTER UPDATE OF in_library ON tracks
WHEN NEW.in_library=1 AND OLD.in_library=0 AND json_extract(NEW.json,'$.metadata.ai.extractionId') IS NULL
AND EXISTS(SELECT 1 FROM settings WHERE key='metadata_auto')
BEGIN
    INSERT OR IGNORE INTO metadata_jobs(youtube_id,token,created)
    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000);
END;
CREATE TRIGGER IF NOT EXISTS metadata_member_remove AFTER UPDATE OF in_library ON tracks
WHEN OLD.in_library=1 AND NEW.in_library=0
BEGIN
    DELETE FROM metadata_jobs WHERE youtube_id=OLD.youtube_id;
END;

-- FTS keeps its existing layout. Accepted aliases and group credits participate in search.
CREATE VIEW IF NOT EXISTS searchable_tracks AS
SELECT t.rowid,t.youtube_id,
    t.title || ' ' || coalesce((SELECT group_concat(value,' ') FROM json_each(t.json,'$.metadata.ai.proposal.fields.alternativeTitles')),'') AS title,
    t.artist || ' ' || coalesce((SELECT group_concat(value,' ') FROM json_each(t.json,'$.metadata.ai.proposal.fields.artistGroups')),'')
           || ' ' || coalesce((SELECT group_concat(alias.value,' ') FROM json_each(t.json,'$.metadata.ai.proposal.fields.artists') a,
                               json_each(a.value,'$.aliases') alias WHERE a.type='object'),'') AS artist,
    t.album || ' ' || coalesce((SELECT group_concat(value,' ') FROM json_each(t.json,'$.metadata.ai.proposal.fields.alternativeAlbumTitles')),'') AS album
FROM tracks t;
DROP TRIGGER IF EXISTS tracks_insert;
DROP TRIGGER IF EXISTS tracks_update;
CREATE TRIGGER IF NOT EXISTS tracks_insert AFTER INSERT ON tracks BEGIN
    INSERT INTO search(rowid,youtube_id,title,artist,album)
    SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks WHERE rowid=NEW.rowid;
END;
CREATE TRIGGER IF NOT EXISTS tracks_update AFTER UPDATE OF json,title,artist,album ON tracks
WHEN OLD.title IS NOT NEW.title OR OLD.artist IS NOT NEW.artist OR OLD.album IS NOT NEW.album
     OR json_extract(OLD.json,'$.metadata.ai.extractionId') IS NOT json_extract(NEW.json,'$.metadata.ai.extractionId')
BEGIN
    DELETE FROM search WHERE rowid=OLD.rowid;
    INSERT INTO search(rowid,youtube_id,title,artist,album)
    SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks WHERE rowid=NEW.rowid;
END;
