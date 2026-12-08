CREATE TABLE events_v2 (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id TEXT NOT NULL UNIQUE, action_id TEXT NOT NULL,
    event_type TEXT NOT NULL, origin TEXT NOT NULL, occurred_at INTEGER NOT NULL,
    payload TEXT NOT NULL, schema_version INTEGER NOT NULL DEFAULT 1,
    youtube_id TEXT GENERATED ALWAYS AS (
        CASE WHEN json_valid(payload) THEN
            CASE WHEN json_type(payload, '$.youtubeId') = 'text' THEN json_extract(payload, '$.youtubeId') END
        END
    ) VIRTUAL
);
INSERT INTO events_v2(sequence,event_id,action_id,event_type,origin,occurred_at,payload,schema_version)
    SELECT sequence,event_id,action_id,event_type,origin,occurred_at,payload,schema_version FROM events;
DROP TABLE events;
ALTER TABLE events_v2 RENAME TO events;
CREATE INDEX events_action ON events(action_id, sequence);
CREATE INDEX events_track_time ON events(youtube_id, occurred_at, sequence) WHERE youtube_id IS NOT NULL;
CREATE INDEX events_expiry ON events(occurred_at, sequence);
