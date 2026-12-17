CREATE TABLE aggregation_state (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    metrics_version INTEGER NOT NULL,
    cursor INTEGER NOT NULL DEFAULT 0,
    verified_at INTEGER,
    next_maintenance INTEGER NOT NULL DEFAULT 0,
    maintenance_error TEXT,
    raw_pruned_before INTEGER NOT NULL DEFAULT 0,
    history_id TEXT NOT NULL DEFAULT '',
    daily_pruned_before TEXT NOT NULL DEFAULT ''
);
INSERT INTO aggregation_state(singleton,metrics_version) VALUES (1,1);

CREATE TABLE track_stats_daily (
    report_day TEXT NOT NULL, youtube_id TEXT NOT NULL,
    play_starts INTEGER NOT NULL, listened_ms INTEGER NOT NULL,
    natural_completions INTEGER NOT NULL, manual_skips INTEGER NOT NULL,
    failed_sessions INTEGER NOT NULL, evaluable_sessions INTEGER NOT NULL,
    qualified_plays INTEGER NOT NULL, last_played_at INTEGER NOT NULL,
    PRIMARY KEY(report_day, youtube_id)
) WITHOUT ROWID;
CREATE INDEX track_stats_daily_track ON track_stats_daily(youtube_id, report_day);

CREATE TABLE track_stats_lifetime (
    youtube_id TEXT PRIMARY KEY,
    play_starts INTEGER NOT NULL, listened_ms INTEGER NOT NULL,
    natural_completions INTEGER NOT NULL, manual_skips INTEGER NOT NULL,
    failed_sessions INTEGER NOT NULL, evaluable_sessions INTEGER NOT NULL,
    qualified_plays INTEGER NOT NULL, last_played_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE playback_session_state (
    session_id TEXT PRIMARY KEY, youtube_id TEXT NOT NULL, queue_id TEXT NOT NULL, entry_id TEXT NOT NULL,
    start_at INTEGER, start_seq INTEGER, report_day TEXT, duration_ms INTEGER,
    end_at INTEGER, ended TEXT, played_ms INTEGER, estimated INTEGER NOT NULL DEFAULT 0,
    manual_skip INTEGER NOT NULL DEFAULT 0, outcome INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX playback_session_track ON playback_session_state(youtube_id,start_at DESC,start_seq DESC)
    WHERE start_at IS NOT NULL AND ended IS NOT NULL;
CREATE INDEX playback_session_expiry ON playback_session_state(end_at) WHERE end_at IS NOT NULL;

CREATE TABLE track_queue_summary (
    youtube_id TEXT NOT NULL, queue_id TEXT NOT NULL, added_at INTEGER NOT NULL, sequence INTEGER NOT NULL,
    weight INTEGER NOT NULL,
    PRIMARY KEY(youtube_id, queue_id)
) WITHOUT ROWID;
CREATE INDEX track_queue_recent ON track_queue_summary(youtube_id,added_at DESC,sequence DESC);
CREATE TABLE queued_autoplay (
    youtube_id TEXT NOT NULL, queue_id TEXT NOT NULL, entry_id TEXT NOT NULL, added_at INTEGER NOT NULL,
    PRIMARY KEY(youtube_id,queue_id,entry_id)
) WITHOUT ROWID;
CREATE INDEX queued_autoplay_expiry ON queued_autoplay(added_at);

CREATE TABLE track_transitions (
    youtube_id TEXT NOT NULL, scope TEXT NOT NULL, reference TEXT NOT NULL,
    sequence INTEGER PRIMARY KEY, action_id TEXT NOT NULL, occurred_at INTEGER NOT NULL, direction INTEGER NOT NULL
);
CREATE INDEX track_transition_recent ON track_transitions(youtube_id,scope,reference,occurred_at DESC,sequence DESC);
CREATE INDEX track_transition_expiry ON track_transitions(occurred_at);
CREATE INDEX track_transition_undo ON track_transitions(action_id,youtube_id,scope,reference);
