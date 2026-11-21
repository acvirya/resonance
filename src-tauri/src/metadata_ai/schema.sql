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

CREATE VIEW metadata_incomplete_tracks AS
SELECT youtube_id FROM tracks
WHERE in_library=1 AND json_extract(json,'$.metadata.ai.extractionId') IS NULL
  AND (
    (NOT coalesce(json_extract(json,'$.metadata.manual.title'),edited)
      AND NOT coalesce(json_extract(json,'$.musicTitleAvailable'),json_extract(json,'$.musicMetadata'),0))
    OR (trim(artist)='' AND NOT coalesce(json_extract(json,'$.metadata.manual.artist'),edited))
  );

CREATE TRIGGER metadata_member_insert AFTER INSERT ON tracks
WHEN NEW.in_library=1
AND EXISTS(SELECT 1 FROM settings WHERE key='metadata_auto')
AND EXISTS(SELECT 1 FROM metadata_incomplete_tracks WHERE youtube_id=NEW.youtube_id)
BEGIN
    INSERT INTO metadata_jobs(youtube_id,token,created)
    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000)
    ON CONFLICT(youtube_id) DO NOTHING;
END;
CREATE TRIGGER metadata_member_update AFTER UPDATE OF in_library ON tracks
WHEN NEW.in_library=1 AND OLD.in_library=0
AND EXISTS(SELECT 1 FROM settings WHERE key='metadata_auto')
AND EXISTS(SELECT 1 FROM metadata_incomplete_tracks WHERE youtube_id=NEW.youtube_id)
BEGIN
    INSERT INTO metadata_jobs(youtube_id,token,created)
    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000)
    ON CONFLICT(youtube_id) DO NOTHING;
END;
CREATE TRIGGER metadata_complete_update AFTER UPDATE OF json,title,artist ON tracks
WHEN NEW.in_library=1
AND EXISTS(SELECT 1 FROM metadata_jobs WHERE youtube_id=NEW.youtube_id AND manual=0 AND status IN ('queued','running','failed'))
AND NOT EXISTS(SELECT 1 FROM metadata_incomplete_tracks WHERE youtube_id=NEW.youtube_id)
BEGIN
    DELETE FROM metadata_jobs WHERE youtube_id=NEW.youtube_id AND manual=0 AND status IN ('queued','running','failed');
END;
CREATE TRIGGER metadata_member_remove AFTER UPDATE OF in_library ON tracks
WHEN OLD.in_library=1 AND NEW.in_library=0
BEGIN
    DELETE FROM metadata_jobs WHERE youtube_id=OLD.youtube_id;
END;

-- FTS keeps its existing layout. Accepted aliases and group credits participate in search.
CREATE VIEW searchable_tracks AS
SELECT t.rowid,t.youtube_id,
    t.title || ' ' || coalesce((SELECT group_concat(value,' ') FROM json_each(
        coalesce(t.json -> '$.metadata.overrides.alternativeTitles', t.json -> '$.metadata.ai.proposal.fields.alternativeTitles'))),'')
    || ' ' || coalesce((SELECT group_concat(json_extract(value,'$.name'),' ') FROM json_each(
        coalesce(t.json -> '$.metadata.overrides.titles', t.json -> '$.metadata.ai.proposal.fields.titles'))),'') AS title,
    t.artist || ' ' || coalesce((SELECT group_concat(value,' ') FROM json_each(
        coalesce(t.json -> '$.metadata.overrides.artistGroups', t.json -> '$.metadata.ai.proposal.fields.artistGroups'))),'')
           || ' ' || coalesce((SELECT group_concat(alias.value,' ') FROM json_each(
                               coalesce(t.json -> '$.metadata.overrides.artists', t.json -> '$.metadata.ai.proposal.fields.artists')) a,
                               json_each(a.value,'$.aliases') alias WHERE a.type='object'),'') AS artist,
    t.album || ' ' || coalesce((SELECT group_concat(value,' ') FROM json_each(
        coalesce(t.json -> '$.metadata.overrides.alternativeAlbumTitles', t.json -> '$.metadata.ai.proposal.fields.alternativeAlbumTitles'))),'') AS album
FROM tracks t;
CREATE TRIGGER IF NOT EXISTS tracks_insert AFTER INSERT ON tracks BEGIN
    INSERT INTO search(rowid,youtube_id,title,artist,album)
    SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks WHERE rowid=NEW.rowid;
END;
CREATE TRIGGER IF NOT EXISTS tracks_update AFTER UPDATE OF json,title,artist,album ON tracks
WHEN OLD.title IS NOT NEW.title OR OLD.artist IS NOT NEW.artist OR OLD.album IS NOT NEW.album
     OR json_extract(OLD.json,'$.metadata.ai.extractionId') IS NOT json_extract(NEW.json,'$.metadata.ai.extractionId')
     OR json_extract(OLD.json,'$.metadata.overrides') IS NOT json_extract(NEW.json,'$.metadata.overrides')
BEGIN
    DELETE FROM search WHERE rowid=OLD.rowid;
    INSERT INTO search(rowid,youtube_id,title,artist,album)
    SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks WHERE rowid=NEW.rowid;
END;
