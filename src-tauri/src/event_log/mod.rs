use crate::persistence::{Database, err, now};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use uuid::Uuid;

mod aggregation;
pub(crate) mod home;
mod payload;
mod ranking_signals;
mod retention;
mod schema;
pub(crate) mod statistics;
pub(crate) mod stats_sync;
pub(crate) mod transfer;

pub(crate) use ranking_signals::{MembershipScope, RankingHistory, ranking_history};

type Result<T> = std::result::Result<T, String>;
const TRANSFER_LIMIT: i64 = 512;
const MAX_EVENT_TIMESTAMP: i64 = 8_640_000_000_000_000;

pub(crate) fn install(db: &mut Connection) -> Result<()> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    tx.execute_batch(include_str!("catalogue.sql"))
        .map_err(err)?;
    let has_action_origin: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('event_outbox') WHERE name='action_origin')",
            [],
            |row| row.get(0),
        )
        .map_err(err)?;
    if !has_action_origin {
        tx.execute_batch("ALTER TABLE event_outbox ADD COLUMN action_origin TEXT")
            .map_err(err)?;
    }
    let has_undo_reference: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('event_context') WHERE name='undo_of_action_id')",
        [], |row| row.get(0),
    ).map_err(err)?;
    if !has_undo_reference {
        tx.execute_batch("ALTER TABLE event_context ADD COLUMN undo_of_action_id TEXT")
            .map_err(err)?;
    }
    tx.execute_batch("CREATE TRIGGER IF NOT EXISTS event_outbox_undo_reference AFTER INSERT ON event_outbox
        WHEN new.origin='undo' AND EXISTS(SELECT 1 FROM event_context WHERE undo_of_action_id IS NOT NULL)
        BEGIN
          UPDATE event_outbox SET payload=json_set(payload,'$.undoOfActionId',
            (SELECT undo_of_action_id FROM event_context WHERE singleton=1)) WHERE id=new.id;
        END;").map_err(err)?;
    let at = now();
    if tx
        .execute("INSERT OR IGNORE INTO event_log_state VALUES(1,?1)", [at])
        .map_err(err)?
        == 1
    {
        for (kind, label, only_favorites) in [
            ("collection_add", "Initial Collections", false),
            ("favorite_add", "Initial Favorites", true),
        ] {
            tx.execute(
                "INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
                 SELECT 'baseline-'||?3||'-'||youtube_id,?1,?2,'bootstrap',?3,?4,json_object('youtubeId',youtube_id)
                 FROM tracks WHERE in_library=1 AND (?5=0 OR favorite=1) ORDER BY youtube_id",
                params![Uuid::new_v4().to_string(),label,kind,at,only_favorites],
            ).map_err(err)?;
        }
    }
    tx.commit().map_err(err)
}

pub(crate) fn begin(db: &Connection, label: &str, origin: &str) -> Result<()> {
    db.execute(
        "INSERT INTO event_context(singleton,action_id,label,origin) VALUES(1,?1,?2,?3)",
        params![Uuid::new_v4().to_string(), label, origin],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn begin_undo(db: &Connection, label: &str, original: &str) -> Result<()> {
    begin(db, label, "undo")?;
    db.execute(
        "UPDATE event_context SET undo_of_action_id=?1 WHERE singleton=1",
        [original],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn finish(db: &Connection) -> Result<()> {
    db.execute("DELETE FROM event_context", []).map_err(err)?;
    Ok(())
}

pub(crate) struct EventLog {
    catalogue: Database,
    publisher: std::sync::Mutex<()>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventDraft {
    event_id: String,
    action_id: String,
    label: String,
    origin: String,
    action_origin: String,
    event_type: String,
    occurred_at: i64,
    payload: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventAction {
    action_id: String,
    label: String,
    origin: String,
    occurred_at: i64,
    last_sequence: i64,
    event_count: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Event {
    sequence: i64,
    event_id: String,
    action_id: String,
    event_type: String,
    origin: String,
    occurred_at: i64,
    schema_version: i64,
    payload: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_sequence: Option<i64>,
}

fn read_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    let raw: String = row.get(6)?;
    // Pre-versioned records can contain arbitrary text. Keep the original row
    // intact and its sequence visible, but never project or transfer that data.
    let payload = match serde_json::from_str(&raw) {
        Ok(value @ Value::Object(_)) => value,
        _ => json!({"error": "Unreadable legacy payload"}),
    };
    Ok(Event {
        sequence: row.get(0)?,
        event_id: row.get(1)?,
        action_id: row.get(2)?,
        event_type: row.get(3)?,
        origin: row.get(4)?,
        occurred_at: row.get(5)?,
        payload,
        schema_version: row.get(7)?,
        source_device: None,
        source_sequence: None,
    })
}

impl EventLog {
    pub(crate) fn new(root: &Path) -> Result<Self> {
        let store = Self {
            catalogue: Database::new(root),
            publisher: std::sync::Mutex::new(()),
        };
        let mut db = store.connect()?;
        schema::migrate(&mut db)?;
        transfer::ensure_tables(&db)?;
        Ok(store)
    }

    fn connect(&self) -> Result<Connection> {
        let db = Connection::open(self.catalogue.root().join("data/events.db")).map_err(err)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(err)?;
        Ok(db)
    }

    fn export(&self, path: &Path) -> Result<()> {
        self.publish_pending()?;
        let root = self.catalogue.root();
        crate::persistence::snapshot::export(
            root,
            &root.join("data/events.db"),
            path,
            0x5245_564c,
            include_str!("snapshot.sql"),
        )
    }

    fn append(&self, events: Vec<EventDraft>) -> Result<Vec<usize>> {
        if events.len() > 512 {
            return Err("Event batch exceeds 512 rows".into());
        }
        let mut rejected = Vec::new();
        let mut accepted = Vec::new();
        for (index, event) in events.into_iter().enumerate() {
            if Uuid::parse_str(&event.event_id).is_err()
                || Uuid::parse_str(&event.action_id).is_err()
                || !matches!(event.action_origin.as_str(), "user" | "automatic" | "undo")
                || !matches!(
                    event.origin.as_str(),
                    "user" | "automatic" | "cascade" | "undo"
                )
                || event.label.trim().is_empty()
                || event.label.len() > 120
                || !payload::valid(&event.event_type, &event.payload)
                || !(0..=MAX_EVENT_TIMESTAMP).contains(&event.occurred_at)
            {
                rejected.push(index);
            } else {
                accepted.push(event);
            }
        }
        self.stage(accepted)?;
        Ok(rejected)
    }

    fn stage(&self, events: Vec<EventDraft>) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let mut db = self.catalogue.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload,action_origin)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            ).map_err(err)?;
            for event in events {
                insert
                    .execute(params![
                        event.event_id,
                        event.action_id,
                        event.label,
                        event.origin,
                        event.event_type,
                        event.occurred_at,
                        event.payload.to_string(),
                        event.action_origin
                    ])
                    .map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    }

    pub(crate) fn publish(&self) -> Result<usize> {
        self.publish_batch(i64::MAX)
    }

    fn publish_pending(&self) -> Result<()> {
        let watermark = self
            .catalogue
            .connect()?
            .query_row("SELECT coalesce(max(id),0) FROM event_outbox", [], |row| {
                row.get(0)
            })
            .map_err(err)?;
        self.publish_through(watermark)
    }

    fn publish_through(&self, watermark: i64) -> Result<()> {
        if watermark > 0 {
            while self.publish_batch(watermark)? == TRANSFER_LIMIT as usize {}
        }
        Ok(())
    }

    fn publish_batch(&self, watermark: i64) -> Result<usize> {
        let _guard = self.publisher.lock().map_err(err)?;
        let source = self.catalogue.connect()?;
        let rows = source
            .prepare(
                "SELECT id,event_id,action_id,label,origin,event_type,occurred_at,payload,COALESCE(action_origin,origin)
             FROM event_outbox WHERE id<=?1 ORDER BY id LIMIT ?2",
            )
            .map_err(err)?
            .query_map([watermark, TRANSFER_LIMIT], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        if rows.is_empty() {
            return Ok(0);
        }
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        {
            let raw_cutoff = retention::raw_cutoff(&tx)?;
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO events(event_id,action_id,event_type,origin,occurred_at,payload)
                 VALUES(?1,?2,?3,?4,?5,?6)",
            ).map_err(err)?;
            let mut action = tx.prepare_cached(
                "INSERT INTO actions VALUES(?1,?2,?3,?4,?5,1)
                 ON CONFLICT(action_id) DO UPDATE SET last_sequence=excluded.last_sequence,event_count=event_count+1",
            ).map_err(err)?;
            for (_, event_id, action_id, label, origin, kind, at, payload, action_origin) in &rows {
                if *at < raw_cutoff {
                    continue;
                }
                if insert
                    .execute(params![event_id, action_id, kind, origin, at, payload])
                    .map_err(err)?
                    == 1
                {
                    let sequence = tx.last_insert_rowid();
                    action
                        .execute(params![action_id, label, action_origin, at, sequence])
                        .map_err(err)?;
                    if matches!(kind.as_str(), "playback_start" | "playback_end") {
                        update_active_playback(
                            &tx,
                            kind,
                            sequence,
                            &serde_json::from_str(payload).map_err(err)?,
                        )?;
                    }
                }
            }
        }
        tx.commit().map_err(err)?;
        source
            .execute(
                "DELETE FROM event_outbox WHERE id<=?1",
                [rows.last().unwrap().0],
            )
            .map_err(err)?;
        Ok(rows.len())
    }

    fn actions(&self, before: Option<i64>) -> Result<Vec<EventAction>> {
        self.publish_pending()?;
        let db = self.connect()?;
        let mut sql = db
            .prepare(
                "SELECT action_id,label,origin,occurred_at,last_sequence,event_count FROM actions
             WHERE last_sequence < ?1 ORDER BY last_sequence DESC LIMIT 30",
            )
            .map_err(err)?;
        sql.query_map([before.unwrap_or(i64::MAX)], |r| {
            Ok(EventAction {
                action_id: r.get(0)?,
                label: r.get(1)?,
                origin: r.get(2)?,
                occurred_at: r.get(3)?,
                last_sequence: r.get(4)?,
                event_count: r.get(5)?,
            })
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
    }

    fn detail(&self, action_id: &str, after: Option<i64>) -> Result<Vec<Event>> {
        self.publish_pending()?;
        let db = self.connect()?;
        let mut sql = db.prepare(
            "SELECT e.sequence,e.event_id,e.action_id,e.event_type,e.origin,e.occurred_at,e.payload,e.schema_version,
                 s.device,s.source_sequence
             FROM events e LEFT JOIN event_sources s ON s.event_id=e.event_id
             WHERE e.action_id=?1 AND e.sequence>?2 ORDER BY e.sequence LIMIT 100",
        ).map_err(err)?;
        sql.query_map(params![action_id, after.unwrap_or(0)], |row| {
            let mut event = read_event(row)?;
            event.source_device = row.get(8)?;
            event.source_sequence = row.get(9)?;
            Ok(event)
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
    }

    fn checkpoint(&self, session: &str, position: i64, played: i64) -> Result<()> {
        self.publish_playback_pending()?;
        self.connect()?.execute(
            "UPDATE active_playback SET position_ms=?2,played_ms=?3 WHERE session_id=?1 AND played_ms<=?3",
            params![session,position.max(0),played.max(0)],
        ).map_err(err)?;
        Ok(())
    }

    pub(crate) fn close_sessions(&self, reason: &str) -> Result<()> {
        self.publish_playback_pending()?;
        let db = self.connect()?;
        let mut query = db.prepare("SELECT session_id,identities,position_ms,played_ms FROM active_playback ORDER BY session_id").map_err(err)?;
        let action_id = Uuid::new_v4().to_string();
        let events = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?
            .into_iter()
            .map(|(session, ids, position, played)| {
                let mut payload: Value = serde_json::from_str(&ids).map_err(err)?;
                payload["endPositionMs"] = json!(position);
                payload["playedMs"] = json!(played);
                payload["reason"] = json!(reason);
                payload["positionEstimated"] = json!(true);
                Ok(EventDraft {
                    event_id: format!("recovered-{session}"),
                    action_id: action_id.clone(),
                    label: match reason {
                        "app_closed" => "Close application",
                        "renderer_restarted" => "Restart player",
                        _ => "Recover playback history",
                    }
                    .into(),
                    origin: "automatic".into(),
                    action_origin: "automatic".into(),
                    event_type: "playback_end".into(),
                    occurred_at: now(),
                    payload,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if events.is_empty() {
            return Ok(());
        }
        self.stage(events)?;
        self.publish_playback_pending()
    }

    fn publish_playback_pending(&self) -> Result<()> {
        let watermark = self
            .catalogue
            .connect()?
            .query_row(
                "SELECT coalesce(max(id),0) FROM event_outbox
             WHERE event_type IN ('playback_start','playback_end')",
                [],
                |row| row.get(0),
            )
            .map_err(err)?;
        self.publish_through(watermark)
    }
}

fn update_active_playback(db: &Connection, kind: &str, sequence: i64, data: &Value) -> Result<()> {
    let (Some(session), Some(track), Some(queue), Some(entry)) = (
        data["playbackSessionId"].as_str(),
        data["youtubeId"].as_str(),
        data["queueId"].as_str(),
        data["queueEntryId"].as_str(),
    ) else {
        return Ok(());
    };
    if kind == "playback_start" {
        let ids = json!({"youtubeId":track,"queueId":queue,"queueEntryId":entry,"playbackSessionId":session});
        db.prepare_cached("INSERT OR IGNORE INTO active_playback
            SELECT ?1,?2,?3,0 WHERE NOT EXISTS(
                SELECT 1 FROM events WHERE playback_session_id=?1 AND sequence<?4 AND (
                    (event_type='playback_start' AND youtube_id IS NOT NULL
                     AND json_type(payload,'$.queueId')='text' AND json_type(payload,'$.queueEntryId')='text')
                    OR (event_type='playback_end' AND youtube_id=?5
                        AND json_extract(payload,'$.queueId')=?6 AND json_extract(payload,'$.queueEntryId')=?7
                        AND json_type(payload,'$.reason')='text')
                )
            ) AND NOT EXISTS(SELECT 1 FROM playback_session_state WHERE session_id=?1 AND start_at IS NOT NULL)")
            .map_err(err)?.execute(params![session,ids.to_string(),data["startPositionMs"].as_i64().unwrap_or(0),
                sequence,track,queue,entry]).map_err(err)?;
    } else if data["reason"].is_string() {
        db.prepare_cached("DELETE FROM active_playback WHERE session_id=?1 AND json_extract(identities,'$.youtubeId')=?2
            AND json_extract(identities,'$.queueId')=?3 AND json_extract(identities,'$.queueEntryId')=?4")
            .map_err(err)?.execute(params![session,track,queue,entry]).map_err(err)?;
    }
    Ok(())
}

/// Attach the Events Log read-only so a caller can reuse one listening snapshot.
pub(crate) fn attach_projection(db: &Connection, root: &Path) -> Result<bool> {
    let file = root.join("data/events.db");
    if !file.is_file() {
        return Ok(false);
    }
    let mut uri = tauri::Url::from_file_path(file).map_err(|_| "Invalid history database path")?;
    uri.set_query(Some("mode=ro"));
    db.execute("ATTACH DATABASE ?1 AS events_db", [uri.as_str()])
        .map_err(err)?;
    Ok(true)
}

pub(crate) fn projection_verified(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT verified_at IS NOT NULL FROM events_db.aggregation_state",
        [],
        |r| r.get(0),
    )
    .map_err(err)
}

pub(crate) fn start_publisher(app: tauri::AppHandle) {
    use tauri::Manager;
    tauri::async_runtime::spawn(async move {
        loop {
            let handle = app.clone();
            let full = matches!(
                tauri::async_runtime::spawn_blocking(move || {
                    let log = handle.state::<EventLog>();
                    let publishing = log.publish()? == TRANSFER_LIMIT as usize;
                    let aggregating = log.aggregate()?;
                    if !publishing && !aggregating {
                        log.maintain_aggregates()?;
                    }
                    Ok::<_, String>(publishing || aggregating)
                })
                .await,
                Ok(Ok(true))
            );
            tokio::time::sleep(if full {
                Duration::from_millis(25)
            } else {
                Duration::from_secs(3)
            })
            .await;
        }
    });
}

#[tauri::command]
pub(crate) async fn events_append(
    app: tauri::AppHandle,
    events: Vec<EventDraft>,
) -> Result<Vec<usize>> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || app.state::<EventLog>().append(events))
        .await
        .map_err(err)?
}

#[tauri::command]
pub(crate) async fn events_actions(
    app: tauri::AppHandle,
    before: Option<i64>,
) -> Result<Vec<EventAction>> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || app.state::<EventLog>().actions(before))
        .await
        .map_err(err)?
}

#[tauri::command]
pub(crate) async fn events_detail(
    app: tauri::AppHandle,
    action_id: String,
    after: Option<i64>,
) -> Result<Vec<Event>> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || app.state::<EventLog>().detail(&action_id, after))
        .await
        .map_err(err)?
}

#[tauri::command]
pub(crate) async fn events_checkpoint(
    app: tauri::AppHandle,
    session_id: String,
    position_ms: i64,
    played_ms: i64,
) -> Result<()> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<EventLog>()
            .checkpoint(&session_id, position_ms, played_ms)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub(crate) async fn events_export(app: tauri::AppHandle, path: std::path::PathBuf) -> Result<()> {
    use crate::persistence::document::Document;
    use tauri::Manager;
    let document = Document::for_write(&app, path)?;
    let worker = app.clone();
    let document = tauri::async_runtime::spawn_blocking(move || {
        worker.state::<EventLog>().export(document.path())?;
        Ok::<_, String>(document)
    })
    .await
    .map_err(err)??;
    document.publish(&app).await
}

#[tauri::command]
pub(crate) async fn events_renderer_started(app: tauri::AppHandle) -> Result<()> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<EventLog>().close_sessions("renderer_restarted")
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests;
