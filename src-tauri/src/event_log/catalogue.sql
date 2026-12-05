CREATE TABLE IF NOT EXISTS event_outbox (
  id INTEGER PRIMARY KEY AUTOINCREMENT, event_id TEXT NOT NULL UNIQUE,
  action_id TEXT NOT NULL, label TEXT NOT NULL, origin TEXT NOT NULL,
  event_type TEXT NOT NULL, occurred_at INTEGER NOT NULL, payload TEXT NOT NULL,
  action_origin TEXT
);
CREATE INDEX IF NOT EXISTS event_outbox_playback
  ON event_outbox(id) WHERE event_type IN ('playback_start','playback_end');
CREATE TABLE IF NOT EXISTS event_log_state (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  baseline_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS event_context (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  action_id TEXT NOT NULL, label TEXT NOT NULL, origin TEXT NOT NULL
);
CREATE VIEW IF NOT EXISTS event_action_context AS
  SELECT COALESCE(c.action_id, u.id, lower(hex(randomblob(16)))) AS action_id,
    COALESCE(c.label, u.label, 'Catalogue change') AS label,
    COALESCE(c.origin, 'user') AS origin
  FROM undo_context uc
  LEFT JOIN undo_events u ON u.id=uc.event_id
  LEFT JOIN event_context c ON c.singleton=1
  WHERE uc.singleton=1;

CREATE TRIGGER IF NOT EXISTS event_track_insert AFTER INSERT ON tracks
WHEN new.in_library=1 OR new.favorite=1 BEGIN
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,origin,'collection_add',
      CAST(unixepoch('subsec')*1000 AS INTEGER),json_object('youtubeId',new.youtube_id)
    FROM event_action_context WHERE new.in_library=1;
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,origin,'favorite_add',
      CAST(unixepoch('subsec')*1000 AS INTEGER),json_object('youtubeId',new.youtube_id)
    FROM event_action_context WHERE new.favorite=1;
END;
CREATE TRIGGER IF NOT EXISTS event_track_update AFTER UPDATE OF in_library,favorite ON tracks
WHEN old.in_library<>new.in_library OR old.favorite<>new.favorite BEGIN
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,origin,
      CASE new.in_library WHEN 1 THEN 'collection_add' ELSE 'collection_remove' END,
      CAST(unixepoch('subsec')*1000 AS INTEGER),json_object('youtubeId',new.youtube_id)
    FROM event_action_context WHERE old.in_library<>new.in_library;
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,
      CASE WHEN origin='user' AND old.in_library=1 AND new.in_library=0 THEN 'cascade' ELSE origin END,
      CASE new.favorite WHEN 1 THEN 'favorite_add' ELSE 'favorite_remove' END,
      CAST(unixepoch('subsec')*1000 AS INTEGER),json_object('youtubeId',new.youtube_id)
    FROM event_action_context WHERE old.favorite<>new.favorite;
END;
CREATE TRIGGER IF NOT EXISTS event_track_delete AFTER DELETE ON tracks
WHEN old.in_library=1 OR old.favorite=1 BEGIN
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,origin,'collection_remove',
      CAST(unixepoch('subsec')*1000 AS INTEGER),json_object('youtubeId',old.youtube_id)
    FROM event_action_context WHERE old.in_library=1;
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,origin,'favorite_remove',
      CAST(unixepoch('subsec')*1000 AS INTEGER),json_object('youtubeId',old.youtube_id)
    FROM event_action_context WHERE old.favorite=1;
END;
CREATE TRIGGER IF NOT EXISTS event_playlist_add AFTER INSERT ON playlist_tracks BEGIN
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,origin,'playlist_add',CAST(unixepoch('subsec')*1000 AS INTEGER),
      json_object('youtubeId',new.youtube_id,'playlistId',new.playlist_id) FROM event_action_context;
END;
CREATE TRIGGER IF NOT EXISTS event_playlist_remove AFTER DELETE ON playlist_tracks BEGIN
  INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
    SELECT lower(hex(randomblob(16))),action_id,label,
      CASE WHEN origin='user' AND (EXISTS(SELECT 1 FROM tracks WHERE youtube_id=old.youtube_id AND in_library=0)
        OR NOT EXISTS(SELECT 1 FROM playlists WHERE id=old.playlist_id)) THEN 'cascade' ELSE origin END,
      'playlist_remove',CAST(unixepoch('subsec')*1000 AS INTEGER),
      json_object('youtubeId',old.youtube_id,'playlistId',old.playlist_id) FROM event_action_context;
END;
