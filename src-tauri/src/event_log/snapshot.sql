CREATE TABLE actions (
    action_id TEXT PRIMARY KEY, label TEXT NOT NULL, origin TEXT NOT NULL,
    occurred_at INTEGER NOT NULL, last_sequence INTEGER NOT NULL, event_count INTEGER NOT NULL
);
INSERT INTO actions SELECT action_id, label, origin, occurred_at, last_sequence, event_count FROM source.actions;

CREATE TABLE events (
    sequence INTEGER PRIMARY KEY, event_id TEXT NOT NULL UNIQUE, action_id TEXT NOT NULL,
    event_type TEXT NOT NULL, origin TEXT NOT NULL, occurred_at INTEGER NOT NULL,
    payload TEXT NOT NULL, schema_version INTEGER NOT NULL
);
INSERT INTO events
    SELECT sequence, event_id, action_id, event_type, origin, occurred_at, payload, schema_version
    FROM source.events;
CREATE INDEX events_action ON events(action_id, sequence);
