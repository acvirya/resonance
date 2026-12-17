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
), lifetime AS (
    SELECT youtube_id,count(*),sum(listened_ms),sum(completed),sum(skipped),sum(failed),sum(completed+skipped),sum(qualified),max(start_at)
    FROM facts GROUP BY youtube_id
), daily AS (
    SELECT report_day,youtube_id,count(*),sum(listened_ms),sum(completed),sum(skipped),sum(failed),sum(completed+skipped),sum(qualified),max(start_at)
    FROM facts WHERE report_day>=(SELECT day FROM daily_boundary) GROUP BY report_day,youtube_id
), raw_starts AS (
    SELECT DISTINCT json_extract(payload,'$.playbackSessionId'),youtube_id
    FROM source.events WHERE event_type='playback_start' AND youtube_id IS NOT NULL
    AND sequence<=(SELECT cursor FROM source.aggregation_state)
    AND json_type(payload,'$.playbackSessionId')='text' AND json_type(payload,'$.queueId')='text'
    AND json_type(payload,'$.queueEntryId')='text'
), recorded AS (
    SELECT session_id,youtube_id FROM source.playback_session_state WHERE start_at IS NOT NULL
), raw_ends AS (
    SELECT s.session_id,e.occurred_at,json_extract(e.payload,'$.reason') AS reason,
           json_extract(e.payload,'$.playedMs') AS played_ms,
           coalesce(json_extract(e.payload,'$.positionEstimated'),0) AS estimated,
           row_number() OVER (PARTITION BY s.session_id
             ORDER BY coalesce(json_extract(e.payload,'$.positionEstimated'),0),e.sequence) AS position
    FROM source.events e JOIN source.playback_session_state s
      ON e.youtube_id=s.youtube_id AND json_extract(e.payload,'$.playbackSessionId')=s.session_id
      AND json_extract(e.payload,'$.queueId')=s.queue_id AND json_extract(e.payload,'$.queueEntryId')=s.entry_id
    WHERE e.event_type='playback_end' AND e.sequence<=(SELECT cursor FROM source.aggregation_state)
      AND e.youtube_id IS NOT NULL AND s.start_at IS NOT NULL
)
SELECT NOT EXISTS(SELECT * FROM raw_starts EXCEPT SELECT * FROM recorded)
   AND NOT EXISTS(SELECT * FROM recorded EXCEPT SELECT * FROM raw_starts)
   AND NOT EXISTS(SELECT session_id,occurred_at,reason,played_ms,estimated FROM raw_ends WHERE position=1
        EXCEPT SELECT session_id,end_at,ended,played_ms,estimated FROM source.playback_session_state WHERE start_at IS NOT NULL AND ended IS NOT NULL)
   AND NOT EXISTS(SELECT session_id,end_at,ended,played_ms,estimated FROM source.playback_session_state WHERE start_at IS NOT NULL AND ended IS NOT NULL
        EXCEPT SELECT session_id,occurred_at,reason,played_ms,estimated FROM raw_ends WHERE position=1)
   AND NOT EXISTS(SELECT * FROM lifetime EXCEPT SELECT * FROM source.track_stats_lifetime)
   AND NOT EXISTS(SELECT * FROM source.track_stats_lifetime EXCEPT SELECT * FROM lifetime)
   AND NOT EXISTS(SELECT * FROM daily EXCEPT SELECT * FROM source.track_stats_daily WHERE report_day>=(SELECT day FROM daily_boundary))
   AND NOT EXISTS(SELECT * FROM source.track_stats_daily WHERE report_day>=(SELECT day FROM daily_boundary) EXCEPT SELECT * FROM daily);
