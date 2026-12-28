DROP TRIGGER IF EXISTS metadata_member_insert;
DROP TRIGGER IF EXISTS metadata_member_update;
DROP TRIGGER IF EXISTS metadata_complete_update;
DROP TRIGGER IF EXISTS metadata_member_remove;
DROP VIEW IF EXISTS metadata_auto_tracks;

CREATE VIEW metadata_auto_tracks AS
SELECT youtube_id FROM metadata_source_tracks
WHERE EXISTS(SELECT 1 FROM settings WHERE key='metadata_override_youtube_music')
UNION ALL
SELECT youtube_id FROM metadata_incomplete_tracks
WHERE NOT EXISTS(SELECT 1 FROM settings WHERE key='metadata_override_youtube_music');

CREATE TRIGGER metadata_member_insert AFTER INSERT ON tracks
WHEN NEW.in_library=1
AND EXISTS(SELECT 1 FROM settings WHERE key='metadata_auto')
AND EXISTS(SELECT 1 FROM metadata_auto_tracks WHERE youtube_id=NEW.youtube_id)
BEGIN
    INSERT INTO metadata_jobs(youtube_id,token,created)
    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000)
    ON CONFLICT(youtube_id) DO NOTHING;
END;

-- Also covers Undo restoring source metadata after a manual edit or an extraction.
CREATE TRIGGER metadata_member_update AFTER UPDATE OF in_library,edited,json ON tracks
WHEN NEW.in_library=1
AND (OLD.in_library=0 OR OLD.edited=1 OR json_extract(OLD.json,'$.metadata.extractionId') IS NOT NULL)
AND EXISTS(SELECT 1 FROM settings WHERE key='metadata_auto')
AND EXISTS(SELECT 1 FROM metadata_auto_tracks WHERE youtube_id=NEW.youtube_id)
BEGIN
    INSERT INTO metadata_jobs(youtube_id,token,created)
    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000)
    ON CONFLICT(youtube_id) DO NOTHING;
END;

-- Leave active work available for reconciliation. A narrower policy only hides jobs
-- for complete Music tracks so enabling override can reuse their current attempt.
CREATE TRIGGER metadata_complete_update AFTER UPDATE OF json,edited,artist ON tracks
WHEN NEW.in_library=1
AND EXISTS(SELECT 1 FROM metadata_jobs WHERE youtube_id=NEW.youtube_id AND manual=0 AND discard_result=0
    AND status IN ('queued','failed') AND batch_configuration IS NULL)
AND NOT EXISTS(SELECT 1 FROM metadata_source_tracks WHERE youtube_id=NEW.youtube_id)
BEGIN
    DELETE FROM metadata_jobs WHERE youtube_id=NEW.youtube_id AND manual=0 AND discard_result=0
    AND status IN ('queued','failed') AND batch_configuration IS NULL;
END;

CREATE TRIGGER metadata_member_remove AFTER UPDATE OF in_library ON tracks
WHEN OLD.in_library=1 AND NEW.in_library=0
BEGIN
    -- A paid batch may still be awaiting its first response or its final usage.
    UPDATE metadata_jobs SET discard_result=1
    WHERE youtube_id=OLD.youtube_id AND status IN ('running','submitted')
        AND batch_configuration IS NOT NULL;
    DELETE FROM metadata_jobs WHERE youtube_id=OLD.youtube_id
        AND (batch_configuration IS NULL OR status NOT IN ('running','submitted'));
END;
