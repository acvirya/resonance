CREATE TABLE IF NOT EXISTS sync_state (
  row INTEGER PRIMARY KEY CHECK(row=1),
  device TEXT NOT NULL, account TEXT, enabled INTEGER NOT NULL DEFAULT 0,
  applying INTEGER NOT NULL DEFAULT 0, cursor TEXT, last_sync INTEGER,
  blocked TEXT, ack TEXT
);
INSERT OR IGNORE INTO sync_state(row,device) VALUES(1,lower(hex(randomblob(16))));
CREATE TABLE IF NOT EXISTS sync_credentials (
  row INTEGER PRIMARY KEY CHECK(row=1), consent_required INTEGER NOT NULL DEFAULT 0
);
INSERT OR IGNORE INTO sync_credentials(row) VALUES(1);
-- Earlier builds could pause an enrolled device while retaining valid credentials.
UPDATE sync_state SET enabled=1 WHERE row=1 AND account IS NOT NULL AND enabled=0
  AND (SELECT consent_required FROM sync_credentials WHERE row=1)=0;
CREATE TABLE IF NOT EXISTS sync_dirty (
  kind TEXT NOT NULL, entity TEXT NOT NULL, item TEXT NOT NULL,
  PRIMARY KEY(kind,entity,item)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sync_incarnations (
  kind TEXT NOT NULL, entity TEXT NOT NULL, token TEXT NOT NULL,
  PRIMARY KEY(kind,entity)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sync_registers (
  kind TEXT NOT NULL, entity TEXT NOT NULL, item TEXT NOT NULL, field TEXT NOT NULL, claims TEXT NOT NULL,
  PRIMARY KEY(kind,entity,item,field)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS sync_member_source ON sync_registers(item) WHERE kind='member';
CREATE TABLE IF NOT EXISTS sync_progress(device TEXT PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sync_outbox (
  seq INTEGER PRIMARY KEY, body TEXT NOT NULL, drive_id TEXT, uploaded INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS sync_pending_upload ON sync_outbox(seq) WHERE uploaded=0;
CREATE TABLE IF NOT EXISTS sync_inbox (
  device TEXT NOT NULL, seq INTEGER NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY(device,seq)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sync_files (
  id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, digest TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sync_peers (
  device TEXT PRIMARY KEY, revision INTEGER NOT NULL, progress TEXT NOT NULL, digest TEXT NOT NULL, at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sync_undo_entities (
  event_id TEXT NOT NULL REFERENCES undo_events(id) ON DELETE CASCADE,
  kind TEXT NOT NULL, entity TEXT NOT NULL, item TEXT NOT NULL,
  PRIMARY KEY(event_id,kind,entity,item)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sync_undo_blocked (
  event_id TEXT PRIMARY KEY REFERENCES undo_events(id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE TRIGGER IF NOT EXISTS sync_track_insert AFTER INSERT ON tracks
WHEN new.in_library=1 AND (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_incarnations VALUES('track',new.youtube_id,lower(hex(randomblob(16))))
    ON CONFLICT(kind,entity) DO UPDATE SET token=excluded.token;
  INSERT INTO sync_dirty VALUES('track',new.youtube_id,'') ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'track',new.youtube_id,'' FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_track_update AFTER UPDATE OF json,in_library,removed,favorite,added ON tracks
WHEN (old.in_library=1 OR new.in_library=1)
  AND (old.json IS NOT new.json OR old.in_library<>new.in_library OR old.removed<>new.removed
       OR old.favorite<>new.favorite OR old.added<>new.added)
  AND (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_incarnations
    SELECT 'track',new.youtube_id,lower(hex(randomblob(16)))
    WHERE new.in_library=1 AND new.removed=0 AND (old.in_library=0 OR old.removed=1)
    ON CONFLICT(kind,entity) DO UPDATE SET token=excluded.token;
  INSERT INTO sync_dirty VALUES('track',new.youtube_id,'') ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'track',new.youtube_id,'' FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_track_delete AFTER DELETE ON tracks
WHEN old.in_library=1 AND (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_dirty VALUES('track',old.youtube_id,'') ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'track',old.youtube_id,'' FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_playlist_insert AFTER INSERT ON playlists
WHEN (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_incarnations VALUES('playlist',new.id,lower(hex(randomblob(16))))
    ON CONFLICT(kind,entity) DO UPDATE SET token=excluded.token;
  INSERT INTO sync_dirty VALUES('playlist',new.id,'') ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'playlist',new.id,'' FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_playlist_update AFTER UPDATE ON playlists
WHEN (old.name IS NOT new.name OR old.pinned IS NOT new.pinned OR old.cover IS NOT new.cover)
  AND (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_dirty VALUES('playlist',new.id,'') ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'playlist',new.id,'' FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_playlist_delete AFTER DELETE ON playlists
WHEN (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_dirty VALUES('playlist',old.id,'') ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'playlist',old.id,'' FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_member_insert AFTER INSERT ON playlist_tracks
WHEN (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_dirty VALUES('member',new.playlist_id,new.youtube_id) ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'member',new.playlist_id,new.youtube_id FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_member_update AFTER UPDATE OF position ON playlist_tracks
WHEN old.position<>new.position AND (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_dirty VALUES('member',new.playlist_id,new.youtube_id) ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'member',new.playlist_id,new.youtube_id FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS sync_member_delete AFTER DELETE ON playlist_tracks
WHEN (SELECT account IS NOT NULL AND applying=0 FROM sync_state WHERE row=1) BEGIN
  INSERT INTO sync_dirty VALUES('member',old.playlist_id,old.youtube_id) ON CONFLICT DO NOTHING;
  INSERT INTO sync_undo_entities
    SELECT event_id,'member',old.playlist_id,old.youtube_id FROM undo_context WHERE singleton=1 AND event_id IS NOT NULL
    ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER IF NOT EXISTS sync_remote_no_events BEFORE INSERT ON event_outbox
WHEN (SELECT applying FROM sync_state WHERE row=1)=1 BEGIN
  SELECT RAISE(IGNORE);
END;
CREATE TABLE IF NOT EXISTS sync_ack_upload (
  row INTEGER PRIMARY KEY CHECK(row=1), body TEXT NOT NULL, drive_id TEXT
);
