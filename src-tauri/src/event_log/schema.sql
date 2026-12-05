CREATE TABLE IF NOT EXISTS events (
    sequence INTEGER PRIMARY KEY, event_id TEXT NOT NULL UNIQUE, action_id TEXT NOT NULL,
    event_type TEXT NOT NULL, origin TEXT NOT NULL, occurred_at INTEGER NOT NULL,
    payload TEXT NOT NULL, schema_version INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS events_action ON events(action_id, sequence);

CREATE TABLE IF NOT EXISTS actions (
    action_id TEXT PRIMARY KEY, label TEXT NOT NULL, origin TEXT NOT NULL,
    occurred_at INTEGER NOT NULL, last_sequence INTEGER NOT NULL, event_count INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS actions_recent ON actions(last_sequence DESC);

CREATE TABLE IF NOT EXISTS active_playback (
    session_id TEXT PRIMARY KEY, identities TEXT NOT NULL, position_ms INTEGER NOT NULL,
    played_ms INTEGER NOT NULL
);

ALTER TABLE events ADD COLUMN youtube_id TEXT GENERATED ALWAYS AS (
    CASE WHEN json_valid(payload) THEN
      CASE WHEN json_type(payload, '$.youtubeId') = 'text' THEN json_extract(payload, '$.youtubeId') END
    END
) VIRTUAL;
CREATE INDEX events_track_time ON events(youtube_id, occurred_at, sequence) WHERE youtube_id IS NOT NULL;
