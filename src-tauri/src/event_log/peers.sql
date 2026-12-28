CREATE TABLE IF NOT EXISTS remote_sessions(session_id TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS peer_account(account TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS peer_snapshots(device TEXT PRIMARY KEY, revision INTEGER NOT NULL, name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS local_revision(value INTEGER NOT NULL);
INSERT INTO local_revision SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM local_revision);
CREATE TRIGGER IF NOT EXISTS revision_on_prune AFTER DELETE ON track_stats_daily
BEGIN UPDATE local_revision SET value=value+1; END;
CREATE TRIGGER IF NOT EXISTS session_cleanup AFTER DELETE ON playback_session_state
BEGIN DELETE FROM remote_sessions WHERE session_id=old.session_id; END;
CREATE TABLE IF NOT EXISTS peer_daily (
    device TEXT NOT NULL, report_day TEXT NOT NULL, youtube_id TEXT NOT NULL,
    play_starts INTEGER NOT NULL, listened_ms INTEGER NOT NULL, natural_completions INTEGER NOT NULL, manual_skips INTEGER NOT NULL, failed_sessions INTEGER NOT NULL, evaluable_sessions INTEGER NOT NULL, qualified_plays INTEGER NOT NULL, last_played_at INTEGER NOT NULL,
    PRIMARY KEY(device, report_day, youtube_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS peer_daily_track ON peer_daily(youtube_id);
CREATE VIEW IF NOT EXISTS combined_daily AS
    SELECT report_day, youtube_id, sum(play_starts) AS play_starts,
        sum(listened_ms) AS listened_ms,
        sum(natural_completions) AS natural_completions,
        sum(manual_skips) AS manual_skips,
        sum(failed_sessions) AS failed_sessions,
        sum(evaluable_sessions) AS evaluable_sessions,
        sum(qualified_plays) AS qualified_plays,
        max(last_played_at) AS last_played_at
    FROM (SELECT report_day, youtube_id, play_starts, listened_ms, natural_completions, manual_skips, failed_sessions, evaluable_sessions, qualified_plays, last_played_at FROM track_stats_daily
          UNION ALL SELECT report_day, youtube_id, play_starts, listened_ms, natural_completions, manual_skips, failed_sessions, evaluable_sessions, qualified_plays, last_played_at FROM peer_daily)
    GROUP BY report_day, youtube_id;
CREATE TABLE IF NOT EXISTS peer_lifetime (
    device TEXT NOT NULL, youtube_id TEXT NOT NULL,
    play_starts INTEGER NOT NULL, listened_ms INTEGER NOT NULL, natural_completions INTEGER NOT NULL, manual_skips INTEGER NOT NULL, failed_sessions INTEGER NOT NULL, evaluable_sessions INTEGER NOT NULL, qualified_plays INTEGER NOT NULL, last_played_at INTEGER NOT NULL,
    PRIMARY KEY(device, youtube_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS peer_lifetime_track ON peer_lifetime(youtube_id);
CREATE VIEW IF NOT EXISTS combined_lifetime AS
    SELECT youtube_id, sum(play_starts) AS play_starts,
        sum(listened_ms) AS listened_ms,
        sum(natural_completions) AS natural_completions,
        sum(manual_skips) AS manual_skips,
        sum(failed_sessions) AS failed_sessions,
        sum(evaluable_sessions) AS evaluable_sessions,
        sum(qualified_plays) AS qualified_plays,
        max(last_played_at) AS last_played_at
    FROM (SELECT youtube_id, play_starts, listened_ms, natural_completions, manual_skips, failed_sessions, evaluable_sessions, qualified_plays, last_played_at FROM track_stats_lifetime
          UNION ALL SELECT youtube_id, play_starts, listened_ms, natural_completions, manual_skips, failed_sessions, evaluable_sessions, qualified_plays, last_played_at FROM peer_lifetime)
    GROUP BY youtube_id;
