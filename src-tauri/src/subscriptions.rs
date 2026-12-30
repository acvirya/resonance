use crate::{
    catalogue::Catalogue,
    models::Track,
    youtube_resolver::{YoutubeResolver, artists::valid_channel_id, subscriptions::ChannelUpload},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Notify;

const DAY: i64 = 86_400_000;
const WINDOW: i64 = 30 * DAY;
const COOLDOWN: i64 = 5_000;
const RETRY: i64 = 30 * 60_000;
const PAGE_SIZE: u32 = 24;
const CHANGE_EVENT: &str = "subscription-news-updated";

#[derive(Default)]
pub(crate) struct Subscriptions {
    wake: Arc<Notify>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Filters {
    min_duration: u32,
    max_duration: u32,
}

struct Pending {
    id: String,
    generation: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubscribedChannel {
    channel_id: String,
    name: String,
    subscribed_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewsItem {
    track: Track,
    channel_name: String,
    published_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewsPage {
    uploads: Vec<NewsItem>,
    subscribed: bool,
    checking: bool,
    unavailable: bool,
    has_more: bool,
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Subscriptions {
    pub fn install(catalogue: &Catalogue) -> Result<(), String> {
        let mut db = catalogue.connect()?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS channel_subscriptions(
                channel_id TEXT PRIMARY KEY, name TEXT NOT NULL, generation TEXT NOT NULL,
                next_check INTEGER NOT NULL DEFAULT 0,
                checked INTEGER NOT NULL DEFAULT 0, unavailable INTEGER NOT NULL DEFAULT 0,
                subscribed_at INTEGER);
             CREATE INDEX IF NOT EXISTS channel_subscription_due
                ON channel_subscriptions(next_check,channel_id);
             CREATE TABLE IF NOT EXISTS subscription_uploads(
                channel_id TEXT NOT NULL REFERENCES channel_subscriptions(channel_id) ON DELETE CASCADE,
                video_id TEXT NOT NULL, published_at INTEGER NOT NULL, duration REAL NOT NULL,
                track TEXT NOT NULL, PRIMARY KEY(channel_id,video_id));
             CREATE INDEX IF NOT EXISTS subscription_uploads_latest
                ON subscription_uploads(published_at DESC,video_id,channel_id);
             CREATE INDEX IF NOT EXISTS subscription_uploads_by_video
                ON subscription_uploads(video_id,channel_id);
             CREATE TABLE IF NOT EXISTS subscription_preferences(
                id INTEGER PRIMARY KEY CHECK(id=1), min_duration INTEGER NOT NULL DEFAULT 60,
                max_duration INTEGER NOT NULL DEFAULT 0, next_request INTEGER NOT NULL DEFAULT 0);
             INSERT OR IGNORE INTO subscription_preferences(id) VALUES(1);"
        ).map_err(err)?;
        let has_timestamp = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('channel_subscriptions') WHERE name='subscribed_at')",
            [],
            |row| row.get::<_, bool>(0),
        ).map_err(err)?;
        if !has_timestamp {
            tx.execute(
                "ALTER TABLE channel_subscriptions ADD COLUMN subscribed_at INTEGER",
                [],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    pub fn start(&self, app: AppHandle, catalogue: Catalogue, resolver: YoutubeResolver) {
        let wake = self.wake.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            loop {
                match catalogue
                    .run(|catalogue| pending(&catalogue.connect()?, now()))
                    .await
                {
                    Ok(Some(channel)) => {
                        let task = resolver.tasks.start("subscriptions.refresh", "running");
                        let result = resolver.channel_uploads(&channel.id, now() - WINDOW).await;
                        let success = result.is_ok();
                        let saved = catalogue
                            .run(move |catalogue| {
                                finish_check(&mut catalogue.connect()?, &channel, result, now())
                            })
                            .await;
                        if let Ok(true) = saved {
                            let _ = app.emit(CHANGE_EVENT, ());
                        }
                        task.result(success && saved.is_ok());
                        drop(task);
                        // Always give YouTube a break, including when recording a response fails.
                        let seconds = if saved.is_ok() { 5 } else { 60 };
                        tokio::time::sleep(Duration::from_secs(seconds)).await;
                    }
                    _ => {
                        tokio::select! {
                            _ = wake.notified() => {},
                            _ = tokio::time::sleep(Duration::from_secs(60)) => {},
                        }
                    }
                }
            }
        });
    }
}

fn subscribed(db: &Connection, id: &str) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM channel_subscriptions WHERE channel_id=?1)",
        [id],
        |row| row.get(0),
    )
    .map_err(err)
}

fn set_subscription(db: &Connection, id: &str, name: &str, enabled: bool) -> Result<(), String> {
    if !valid_channel_id(id) {
        return Err("This artist does not have a valid YouTube channel ID".into());
    }
    if enabled {
        let name: String = name.trim().chars().take(200).collect();
        let name = if name.is_empty() { id } else { &name };
        db.execute(
            "INSERT OR IGNORE INTO channel_subscriptions(channel_id,name,generation,subscribed_at) VALUES(?1,?2,?3,?4)",
            params![id, name, uuid::Uuid::new_v4().to_string(), now()],
        ).map_err(err)?;
    } else {
        db.execute(
            "DELETE FROM channel_subscriptions WHERE channel_id=?1",
            [id],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn channels(db: &Connection) -> Result<Vec<SubscribedChannel>, String> {
    let mut query = db
        .prepare(
            "SELECT channel_id,name,subscribed_at FROM channel_subscriptions
         ORDER BY subscribed_at DESC,rowid DESC",
        )
        .map_err(err)?;
    query
        .query_map([], |row| {
            Ok(SubscribedChannel {
                channel_id: row.get(0)?,
                name: row.get(1)?,
                subscribed_at: row.get(2)?,
            })
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}

#[tauri::command]
pub(crate) async fn subscription_channels(
    catalogue: State<'_, Catalogue>,
) -> Result<Vec<SubscribedChannel>, String> {
    catalogue
        .run(|catalogue| channels(&catalogue.connect()?))
        .await
}

fn filters(db: &Connection) -> Result<Filters, String> {
    db.query_row(
        "SELECT min_duration,max_duration FROM subscription_preferences WHERE id=1",
        [],
        |row| {
            Ok(Filters {
                min_duration: row.get(0)?,
                max_duration: row.get(1)?,
            })
        },
    )
    .map_err(err)
}

fn configure(db: &Connection, filters: Filters) -> Result<(), String> {
    if filters.max_duration != 0 && filters.max_duration < filters.min_duration {
        return Err("Maximum duration must be zero or at least the minimum duration".into());
    }
    db.execute(
        "UPDATE subscription_preferences SET min_duration=?1,max_duration=?2 WHERE id=1",
        params![filters.min_duration, filters.max_duration],
    )
    .map_err(err)?;
    Ok(())
}

fn pending(db: &Connection, timestamp: i64) -> Result<Option<Pending>, String> {
    db.query_row(
        "SELECT channel_id,generation FROM channel_subscriptions WHERE next_check<=?1
         AND (SELECT next_request FROM subscription_preferences WHERE id=1)<=?1
         ORDER BY next_check,channel_id LIMIT 1",
        [timestamp],
        |row| {
            Ok(Pending {
                id: row.get(0)?,
                generation: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

fn finish_check(
    db: &mut Connection,
    channel: &Pending,
    result: Result<Vec<ChannelUpload>, String>,
    timestamp: i64,
) -> Result<bool, String> {
    let restricted = result.as_ref().err().is_some_and(|error| {
        error.contains("YouTube HTTP 429") || error.contains("YouTube HTTP 403")
    });
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    tx.execute(
        "UPDATE subscription_preferences SET next_request=?1 WHERE id=1",
        [timestamp + if restricted { RETRY } else { COOLDOWN }],
    )
    .map_err(err)?;
    let changed = tx
        .execute(
            "UPDATE channel_subscriptions SET next_check=?3,checked=1,unavailable=?4
         WHERE channel_id=?1 AND generation=?2",
            params![
                channel.id,
                channel.generation,
                timestamp + if result.is_ok() { DAY } else { RETRY },
                result.is_err()
            ],
        )
        .map_err(err)?
        > 0;
    if changed {
        tx.execute(
            "DELETE FROM subscription_uploads WHERE published_at<?1",
            [timestamp - WINDOW],
        )
        .map_err(err)?;
        if let Ok(uploads) = result {
            let mut insert = tx.prepare_cached(
                "INSERT INTO subscription_uploads(channel_id,video_id,published_at,duration,track)
                 VALUES(?1,?2,?3,?4,?5) ON CONFLICT(channel_id,video_id) DO UPDATE SET
                 duration=excluded.duration,track=excluded.track"
            ).map_err(err)?;
            for upload in uploads {
                if !(timestamp - WINDOW..=timestamp).contains(&upload.published_at) {
                    continue;
                }
                let track = upload.track;
                insert
                    .execute(params![
                        channel.id,
                        track.youtube_id,
                        upload.published_at,
                        track.duration,
                        serde_json::to_string(&track).map_err(err)?,
                    ])
                    .map_err(err)?;
            }
        }
    }
    tx.commit().map_err(err)?;
    Ok(changed)
}

fn news(
    catalogue: &Catalogue,
    offset: u32,
    limit: u32,
    timestamp: i64,
) -> Result<NewsPage, String> {
    let mut db = catalogue.connect()?;
    let tx = db.transaction().map_err(err)?;
    let filters = filters(&tx)?;
    let (subscribed, checking, unavailable) = tx
        .query_row(
            "SELECT COUNT(*)>0, COALESCE(MAX(checked=0),0), COALESCE(MAX(unavailable),0)
         FROM channel_subscriptions",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(err)?;
    let mut statement = tx.prepare_cached(
        "SELECT u.track,c.name,u.published_at,u.video_id FROM subscription_uploads u
         JOIN channel_subscriptions c USING (channel_id)
         WHERE u.published_at BETWEEN ?1 AND ?2 AND u.duration>=?3 AND (?4=0 OR u.duration<=?4)
         AND NOT EXISTS(
            SELECT 1 FROM subscription_uploads d WHERE d.video_id=u.video_id AND d.channel_id<u.channel_id
            AND d.published_at BETWEEN ?1 AND ?2 AND d.duration>=?3 AND (?4=0 OR d.duration<=?4))
         ORDER BY u.published_at DESC,u.video_id,u.channel_id LIMIT ?5 OFFSET ?6"
    ).map_err(err)?;
    let rows = statement
        .query_map(
            params![
                timestamp - WINDOW,
                timestamp,
                filters.min_duration,
                filters.max_duration,
                i64::from(limit) + 1,
                offset
            ],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let limit = limit as usize;
    let has_more = rows.len() > limit;
    let saved = catalogue.lookup_on(&tx, rows.iter().take(limit).map(|row| row.3.as_str()))?;
    let uploads = rows
        .into_iter()
        .zip(saved)
        .map(|((json, channel_name, published_at, _), stored)| {
            let track = match stored {
                Some(track) => track,
                None => serde_json::from_str(&json).map_err(err)?,
            };
            Ok(NewsItem {
                track,
                channel_name,
                published_at,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(NewsPage {
        uploads,
        subscribed,
        checking,
        unavailable,
        has_more,
    })
}

#[tauri::command]
pub(crate) async fn subscription_status(
    catalogue: State<'_, Catalogue>,
    channel_id: String,
) -> Result<bool, String> {
    catalogue
        .run(move |catalogue| subscribed(&catalogue.connect()?, &channel_id))
        .await
}

#[tauri::command]
pub(crate) async fn subscription_set(
    app: AppHandle,
    subscriptions: State<'_, Subscriptions>,
    catalogue: State<'_, Catalogue>,
    channel_id: String,
    name: String,
    enabled: bool,
) -> Result<(), String> {
    catalogue
        .run(move |catalogue| set_subscription(&catalogue.connect()?, &channel_id, &name, enabled))
        .await?;
    if enabled {
        subscriptions.wake.notify_one();
    }
    let _ = app.emit(CHANGE_EVENT, ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn subscription_news(
    catalogue: State<'_, Catalogue>,
    offset: u32,
    limit: Option<u32>,
) -> Result<NewsPage, String> {
    catalogue
        .run(move |catalogue| news(&catalogue, offset, limit.unwrap_or(PAGE_SIZE).max(1), now()))
        .await
}

#[tauri::command]
pub(crate) async fn subscription_filters(
    catalogue: State<'_, Catalogue>,
) -> Result<Filters, String> {
    catalogue
        .run(|catalogue| filters(&catalogue.connect()?))
        .await
}

#[tauri::command]
pub(crate) async fn subscription_configure(
    app: AppHandle,
    catalogue: State<'_, Catalogue>,
    settings: Filters,
) -> Result<(), String> {
    catalogue
        .run(move |catalogue| configure(&catalogue.connect()?, settings))
        .await?;
    let _ = app.emit(CHANGE_EVENT, ());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const FIRST: &str = "UC1111111111111111111111";
    const SECOND: &str = "UC2222222222222222222222";
    const START: i64 = 90 * DAY;

    #[test]
    fn upgrades_legacy_subscriptions_and_preserves_the_original_subscription_date() {
        let dir = tempdir().unwrap();
        let cat = Catalogue::new(dir.path()).unwrap();
        let db = cat.connect().unwrap();
        db.execute_batch(
            "CREATE TABLE channel_subscriptions(
                channel_id TEXT PRIMARY KEY, name TEXT NOT NULL, generation TEXT NOT NULL,
                next_check INTEGER NOT NULL DEFAULT 0,
                checked INTEGER NOT NULL DEFAULT 0, unavailable INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
        db.execute("INSERT INTO channel_subscriptions(channel_id,name,generation) VALUES(?1,'Legacy','old')", [FIRST]).unwrap();
        Subscriptions::install(&cat).unwrap();
        Subscriptions::install(&cat).unwrap();
        set_subscription(&db, SECOND, "New", true).unwrap();
        db.execute(
            "UPDATE channel_subscriptions SET subscribed_at=123 WHERE channel_id=?1",
            [SECOND],
        )
        .unwrap();
        set_subscription(&db, SECOND, "New again", true).unwrap();
        let list = channels(&db).unwrap();
        assert_eq!(list[0].channel_id, SECOND);
        assert_eq!(list[0].name, "New");
        assert_eq!(list[0].subscribed_at, Some(123));
        assert_eq!(list[1].subscribed_at, None);
        set_subscription(&db, SECOND, "", false).unwrap();
        assert_eq!(channels(&db).unwrap()[0].channel_id, FIRST);
    }

    fn upload(id: &str, published_at: i64, duration: f64) -> ChannelUpload {
        ChannelUpload {
            published_at,
            track: serde_json::from_value(serde_json::json!({
                "id": format!("youtube:{id}"), "source": "youtube", "title": id,
                "youtubeId": id, "duration": duration,
            }))
            .unwrap(),
        }
    }

    #[test]
    fn filters_and_deduplicates_recent_uploads_persistently() {
        let dir = tempdir().unwrap();
        let cat = Catalogue::new(dir.path()).unwrap();
        Subscriptions::install(&cat).unwrap();
        let mut db = cat.connect().unwrap();
        set_subscription(&db, FIRST, "First", true).unwrap();
        set_subscription(&db, FIRST, "Name not overwritten", true).unwrap();
        set_subscription(&db, SECOND, "Second", true).unwrap();
        let first = pending(&db, START).unwrap().unwrap();
        assert_eq!(first.id, FIRST);
        finish_check(
            &mut db,
            &first,
            Ok(vec![
                upload("aaaaaaaaaaa", START - DAY, 70.0),
                upload("bbbbbbbbbbb", START - DAY, 58.0),
                upload("ccccccccccc", START - WINDOW - 1, 80.0),
                upload("ddddddddddd", START + 1, 80.0),
                upload("eeeeeeeeeee", START - 2, 150.0),
            ]),
            START,
        )
        .unwrap();
        assert!(pending(&db, START + COOLDOWN - 1).unwrap().is_none());
        let second = pending(&db, START + COOLDOWN).unwrap().unwrap();
        assert_eq!(second.id, SECOND);
        finish_check(
            &mut db,
            &second,
            Ok(vec![upload("aaaaaaaaaaa", START - DAY, 70.0)]),
            START + COOLDOWN,
        )
        .unwrap();
        let mut saved = upload("aaaaaaaaaaa", START - DAY, 70.0).track;
        saved.title = "My title".into();
        cat.remember(saved, "add").unwrap();
        let reopened = Catalogue::new(dir.path()).unwrap();
        Subscriptions::install(&reopened).unwrap();
        let result = news(&reopened, 0, PAGE_SIZE, START + COOLDOWN).unwrap();
        assert!(result.subscribed && !result.checking && !result.has_more);
        assert_eq!(result.uploads.len(), 2);
        assert_eq!(result.uploads[0].track.title, "eeeeeeeeeee");
        assert_eq!(result.uploads[1].channel_name, "First");
        assert_eq!(result.uploads[1].track.title, "My title");
        let first_page = news(&reopened, 0, 1, START + COOLDOWN).unwrap();
        assert!(first_page.has_more);
        assert_eq!(first_page.uploads.len(), 1);
        assert_eq!(
            first_page.uploads[0].track.title,
            result.uploads[0].track.title
        );
        assert!(
            configure(
                &db,
                Filters {
                    min_duration: 90,
                    max_duration: 89
                }
            )
            .is_err()
        );
        configure(
            &db,
            Filters {
                min_duration: 0,
                max_duration: 69,
            },
        )
        .unwrap();
        let filtered = news(&reopened, 0, PAGE_SIZE, START + COOLDOWN).unwrap();
        assert_eq!(filtered.uploads.len(), 1);
        assert_eq!(filtered.uploads[0].track.title, "bbbbbbbbbbb");
        assert!(
            news(&cat, 0, PAGE_SIZE, START + WINDOW)
                .unwrap()
                .uploads
                .is_empty()
        );
        assert!(pending(&db, START + DAY - 1).unwrap().is_none());
        assert_eq!(pending(&db, START + DAY).unwrap().unwrap().id, FIRST);
    }

    #[test]
    fn rate_limit_pauses_all_channels_and_stale_result_cannot_restore_an_unsubscribed_channel() {
        let dir = tempdir().unwrap();
        let cat = Catalogue::new(dir.path()).unwrap();
        Subscriptions::install(&cat).unwrap();
        let mut db = cat.connect().unwrap();
        set_subscription(&db, FIRST, "First", true).unwrap();
        set_subscription(&db, SECOND, "Second", true).unwrap();
        let old = pending(&db, START).unwrap().unwrap();
        set_subscription(&db, FIRST, "", false).unwrap();
        assert!(!subscribed(&db, FIRST).unwrap());
        set_subscription(&db, FIRST, "First again", true).unwrap();
        assert!(
            !finish_check(
                &mut db,
                &old,
                Ok(vec![upload("aaaaaaaaaaa", START, 120.0),]),
                START
            )
            .unwrap()
        );
        let timestamp = START + COOLDOWN;
        assert!(
            news(&cat, 0, PAGE_SIZE, timestamp)
                .unwrap()
                .uploads
                .is_empty()
        );
        let new = pending(&db, timestamp).unwrap().unwrap();
        assert_ne!(old.generation, new.generation);
        finish_check(&mut db, &new, Err("YouTube HTTP 429".into()), timestamp).unwrap();
        assert!(news(&cat, 0, PAGE_SIZE, timestamp).unwrap().unavailable);
        assert!(pending(&db, timestamp + RETRY - 1).unwrap().is_none());
        assert_eq!(pending(&db, timestamp + RETRY).unwrap().unwrap().id, SECOND);
    }
}
