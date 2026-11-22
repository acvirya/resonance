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
