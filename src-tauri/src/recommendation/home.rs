//! Bounded reads for Home. Each request owns its read snapshot.
use super::{Catalogue, Result, Track, err, now};
use crate::event_log::home as history;
use rusqlite::Connection;
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HomeCatalogue {
    recent: Vec<Track>,
    recently_added: Vec<Track>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RediscoveredTrack {
    track: Track,
    last_played_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HomeListening {
    on_repeat: Vec<Track>,
    rediscover: Vec<RediscoveredTrack>,
    week: history::Week,
}

#[tauri::command]
pub(crate) async fn home_catalogue(
    catalogue: tauri::State<'_, Catalogue>,
) -> Result<HomeCatalogue> {
    catalogue.run(|cat| catalogue_snapshot(&cat)).await
}

fn catalogue_snapshot(cat: &Catalogue) -> Result<HomeCatalogue> {
    let mut db = cat.connect()?;
    let snapshot = db.transaction().map_err(err)?;
    let tracks = |sql| -> Result<Vec<Track>> {
        let mut query = snapshot.prepare(sql).map_err(err)?;
        let ids = query
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(err)?;
        load_tracks(
            cat,
            &snapshot,
            ids.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?,
        )
    };
    Ok(HomeCatalogue {
        recent: tracks(
            "SELECT youtube_id FROM tracks WHERE recent>0 ORDER BY recent DESC,youtube_id LIMIT 12",
        )?,
        recently_added: tracks(
            "SELECT youtube_id FROM tracks WHERE in_library=1 AND removed=0 AND added>0
            ORDER BY added DESC,youtube_id LIMIT 12",
        )?,
    })
}

#[tauri::command]
pub(crate) async fn home_listening(
    catalogue: tauri::State<'_, Catalogue>,
) -> Result<Option<HomeListening>> {
    catalogue.run(|cat| listening_snapshot(&cat, now())).await
}

#[tauri::command]
pub(crate) async fn home_discovery_seeds(
    catalogue: tauri::State<'_, Catalogue>,
) -> Result<Vec<String>> {
    catalogue.run(|cat| discovery_snapshot(&cat, now())).await
}

fn discovery_snapshot(cat: &Catalogue, timestamp: i64) -> Result<Vec<String>> {
    let db = cat.connect()?;
    if !crate::event_log::attach_projection(&db, cat.root())? {
        return Ok(Vec::new());
    }
    history::discovery_seeds(&db, timestamp)
}

fn listening_snapshot(cat: &Catalogue, timestamp: i64) -> Result<Option<HomeListening>> {
    let mut db = cat.connect()?;
    if !crate::event_log::attach_projection(&db, cat.root())? {
        return Ok(None);
    }
    let snapshot = db.transaction().map_err(err)?;
    if !crate::event_log::projection_verified(&snapshot)? {
        return Ok(None);
    }
    let on_repeat = load_tracks(
        cat,
        &snapshot,
        history::repeat_tracks(&snapshot, timestamp)?,
    )?;
    let mut rediscover = Vec::new();
    for (id, last_played) in history::rediscover(&snapshot, timestamp)? {
        if let Some(track) = cat.get_on(&snapshot, &id)? {
            rediscover.push(RediscoveredTrack {
                track,
                last_played_at: (last_played > 0).then_some(last_played),
            });
        }
    }
    Ok(Some(HomeListening {
        on_repeat,
        rediscover,
        week: history::week(&snapshot, timestamp)?,
    }))
}

fn load_tracks(cat: &Catalogue, db: &Connection, ids: Vec<String>) -> Result<Vec<Track>> {
    let tracks = ids
        .iter()
        .map(|id| cat.get_on(db, id))
        .collect::<Result<Vec<_>>>()?;
    Ok(tracks.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_log::EventLog;
    use chrono::{Local, TimeZone};
    use rusqlite::params;

    #[test]
    fn discovery_ranks_the_last_24_hours_even_without_a_verified_projection() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let timestamp = now();
        assert!(discovery_snapshot(&cat, timestamp).unwrap().is_empty());
        EventLog::new(root.path()).unwrap();
        let db = Connection::open(root.path().join("data/events.db")).unwrap();
        let add = |id, kind, offset| {
            db.execute(
                "INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload)
                 VALUES(lower(hex(randomblob(16))),'test',?1,'user',?2,?3)",
                params![
                    kind,
                    timestamp + offset,
                    serde_json::json!({"youtubeId": id}).to_string()
                ],
            )
            .unwrap();
        };
        for index in 0..11 {
            add(format!("song{index:07}"), "playback_start", -index);
        }
        add("song0000009".into(), "playback_start", -100);
        for _ in 0..3 {
            add("song0000011".into(), "playback_start", -86_400_000);
            add("song0000012".into(), "playback_start", 1);
            add("song0000013".into(), "playback_skip", -1);
        }
        let result = discovery_snapshot(&cat, timestamp).unwrap();
        assert_eq!(result.len(), 10);
        assert_eq!(&result[..2], ["song0000009", "song0000000"]);
        assert_eq!(result.last().unwrap(), "song0000008");
    }

    #[test]
    fn home_reads_qualified_days_and_matching_weekdays_from_a_real_profile() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        assert!(listening_snapshot(&cat, now()).unwrap().is_none());
        EventLog::new(root.path()).unwrap();
        assert!(listening_snapshot(&cat, now()).unwrap().is_none());
        let timestamp = Local
            .with_ymd_and_hms(2026, 12, 16, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let db = cat.connect().unwrap();
        let id = "song0000001";
        db.execute(
            "INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library,added)
             VALUES(?1,?2,'Song','','',180,1,100)",
            params![id, serde_json::json!({"id":id,"youtubeId":id,"title":"Song","duration":180,"source":"youtube"}).to_string()],
        ).unwrap();
        assert_eq!(catalogue_snapshot(&cat).unwrap().recently_added.len(), 1);
        let events = Connection::open(root.path().join("data/events.db")).unwrap();
        events
            .execute("UPDATE aggregation_state SET verified_at=?1", [timestamp])
            .unwrap();
        for (day, listened, qualified) in [
            ("2026-12-07", 10, 0),
            ("2026-12-09", 50, 2),
            ("2026-12-14", 100, 1),
            ("2026-12-15", 200, 2),
            ("2026-12-16", 30, 0),
        ] {
            events
                .execute(
                    "INSERT INTO track_stats_daily VALUES(?1,?2,1,?3,0,0,0,0,?4,?5)",
                    params![day, id, listened, qualified, timestamp],
                )
                .unwrap();
        }
        let data = listening_snapshot(&cat, timestamp).unwrap().unwrap();
        assert_eq!(data.on_repeat[0].youtube_id.as_deref(), Some(id));
        let value = serde_json::to_value(data).unwrap();
        assert_eq!(
            value["week"]["current"],
            serde_json::json!({"listenedMs":330,"uniqueTracks":1,"activeDays":3})
        );
        assert_eq!(value["week"]["completedDays"]["listenedMs"], 300);
        assert_eq!(value["week"]["previous"]["listenedMs"], 10);
    }
}
