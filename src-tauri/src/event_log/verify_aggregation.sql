WITH daily_boundary AS (
    SELECT max(daily_pruned_before,?1) AS day FROM source.aggregation_state
), facts AS (
    SELECT youtube_id,report_day,start_at,
        coalesce(played_ms,0) AS listened_ms,
        (coalesce(ended,'')='completed' AND NOT estimated) AS completed,
        (coalesce(ended,'')='skipped' AND manual_skip AND NOT estimated) AS skipped,
        coalesce(ended,'')='error' AS failed,
        (ended IS NOT NULL AND ended<>'error' AND NOT estimated
         AND coalesce(played_ms,-1)>=min(30000,coalesce((duration_ms*40+99)/100,30000))) AS qualified
    FROM source.playback_session_state WHERE start_at IS NOT NULL
        AND session_id NOT IN (SELECT session_id FROM source.remote_sessions)
), lifetime AS (
    SELECT youtube_id,count(*),sum(listened_ms),sum(completed),sum(skipped),sum(failed),sum(completed+skipped),sum(qualified),max(start_at)
    FROM facts GROUP BY youtube_id
), daily AS (
    SELECT report_day,youtube_id,count(*),sum(listened_ms),sum(completed),sum(skipped),sum(failed),sum(completed+skipped),sum(qualified),max(start_at)
    FROM facts WHERE report_day>=(SELECT day FROM daily_boundary) GROUP BY report_day,youtube_id
), raw_playback AS MATERIALIZED (
    SELECT playback_session_id AS session_id, youtube_id, sequence, occurred_at, event_type,
        json_extract(payload,'$.queueId') AS queue_id, json_extract(payload,'$.queueEntryId') AS entry_id,
        CASE WHEN json_type(payload,'$.reason')='text' THEN json_extract(payload,'$.reason') END AS reason,
        CASE WHEN json_type(payload,'$.playedMs')='integer' THEN json_extract(payload,'$.playedMs') END AS played_ms,
        CASE WHEN json_type(payload,'$.durationMs')='integer' THEN json_extract(payload,'$.durationMs') END AS duration_ms,
        coalesce(json_type(payload,'$.positionEstimated')='true',0) AS estimated
    FROM source.events WHERE playback_session_id IS NOT NULL AND youtube_id IS NOT NULL
    AND sequence<=(SELECT cursor FROM source.aggregation_state)
    AND json_type(payload,'$.queueId')='text' AND json_type(payload,'$.queueEntryId')='text'
), raw_starts AS (
    SELECT session_id,youtube_id,queue_id,entry_id,occurred_at,sequence,
        CASE WHEN typeof(duration_ms)='integer' AND duration_ms BETWEEN 1 AND 9007199254740991 THEN duration_ms END
    FROM (SELECT *,row_number() OVER (PARTITION BY session_id ORDER BY sequence) AS position
          FROM raw_playback WHERE event_type='playback_start')
    WHERE position=1
), recorded_starts AS (
    SELECT session_id,youtube_id,queue_id,entry_id,start_at,start_seq,duration_ms
    FROM source.playback_session_state WHERE start_at IS NOT NULL
), matching_events AS (
    SELECT e.* FROM raw_playback e JOIN recorded_starts s USING(session_id,youtube_id,queue_id,entry_id)
), raw_ends AS (
    SELECT session_id,occurred_at,reason,
           CASE WHEN typeof(played_ms)='integer' AND played_ms>=0 THEN played_ms END AS played_ms,
           estimated, row_number() OVER (PARTITION BY session_id ORDER BY estimated,sequence) AS position
    FROM matching_events WHERE event_type='playback_end' AND typeof(reason)='text'
), raw_manual_skips AS (
    SELECT DISTINCT session_id FROM matching_events WHERE event_type='playback_skip' AND reason='manual_next'
), recorded_manual_skips AS (
    SELECT session_id FROM source.playback_session_state WHERE start_at IS NOT NULL AND manual_skip=1
)
SELECT NOT EXISTS(SELECT * FROM raw_starts EXCEPT SELECT * FROM recorded_starts)
   AND NOT EXISTS(SELECT * FROM recorded_starts EXCEPT SELECT * FROM raw_starts)
   AND NOT EXISTS(SELECT * FROM raw_manual_skips EXCEPT SELECT * FROM recorded_manual_skips)
   AND NOT EXISTS(SELECT * FROM recorded_manual_skips EXCEPT SELECT * FROM raw_manual_skips)
   AND NOT EXISTS(SELECT session_id,occurred_at,reason,played_ms,estimated FROM raw_ends WHERE position=1
        EXCEPT SELECT session_id,end_at,ended,played_ms,estimated FROM source.playback_session_state WHERE start_at IS NOT NULL AND ended IS NOT NULL)
   AND NOT EXISTS(SELECT session_id,end_at,ended,played_ms,estimated FROM source.playback_session_state WHERE start_at IS NOT NULL AND ended IS NOT NULL
        EXCEPT SELECT session_id,occurred_at,reason,played_ms,estimated FROM raw_ends WHERE position=1)
   AND NOT EXISTS(SELECT * FROM lifetime EXCEPT SELECT * FROM source.track_stats_lifetime)
   AND NOT EXISTS(SELECT * FROM source.track_stats_lifetime EXCEPT SELECT * FROM lifetime)
   AND NOT EXISTS(SELECT * FROM daily EXCEPT SELECT * FROM source.track_stats_daily WHERE report_day>=(SELECT day FROM daily_boundary))
   AND NOT EXISTS(SELECT * FROM source.track_stats_daily WHERE report_day>=(SELECT day FROM daily_boundary) EXCEPT SELECT * FROM daily);
