use crate::{
    catalogue::Catalogue,
    models::Track,
    youtube_resolver::{YoutubeResolver, artists::valid_channel_id, subscriptions::ChannelNews},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Notify;

const DAY: i64 = 86_400_000;
const WINDOW: i64 = 30 * DAY;
const COOLDOWN: i64 = 10_000;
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
    avatar_url: Option<String>,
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
                subscribed_at INTEGER, avatar_url TEXT);
             CREATE TABLE IF NOT EXISTS subscription_avatars(
                channel_id TEXT PRIMARY KEY REFERENCES channel_subscriptions(channel_id) ON DELETE CASCADE,
                image BLOB NOT NULL);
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
        let has_column = |name: &str| {
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('channel_subscriptions')
                 WHERE name=?1)",
                [name],
                |row| row.get::<_, bool>(0),
            )
            .map_err(err)
        };
        if !has_column("subscribed_at")? {
            tx.execute(
                "ALTER TABLE channel_subscriptions ADD COLUMN subscribed_at INTEGER",
                [],
            )
            .map_err(err)?;
        }
        if !has_column("avatar_url")? {
            // Backfill once through the normal scheduler. Keep failed channel retries
            // and the global YouTube cooldown intact.
            tx.execute_batch(
                "ALTER TABLE channel_subscriptions ADD COLUMN avatar_url TEXT;
                 UPDATE channel_subscriptions SET next_check=0 WHERE unavailable=0;",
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
                        if !crate::network::online() {
                            let _ = crate::network::subscribe().wait_for(|online| *online).await;
                            continue;
                        }
                        let task = resolver.tasks.start("subscriptions.refresh", "running");
                        let result = resolver
                            .channel_news(
                                &channel.id,
                                now() - WINDOW,
                                channel.avatar_url.as_deref(),
                            )
                            .await;
                        if result
                            .as_ref()
                            .is_err_and(|error| crate::network::is_transport(error))
                        {
                            task.status("waiting", Some("connection"));
                            tokio::select! {
                                _ = crate::network::wait() => {},
                                _ = wake.notified() => {},
                            }
                            continue;
                        }
                        let channel_id = channel.id.clone();
                        let success = result.is_ok();
                        let saved = catalogue
                            .run(move |catalogue| {
                                finish_check(&mut catalogue.connect()?, &channel, result, now())
                            })
                            .await;
                        if let Ok(true) = saved {
                            let _ = app.emit(CHANGE_EVENT, &channel_id);
                        }
                        task.result(success && saved.is_ok());
                        drop(task);
                        // Always give YouTube a break, including when recording a response fails.
                        let delay = if saved.is_ok() {
                            COOLDOWN as u64
                        } else {
                            60_000
                        };
                        tokio::time::sleep(Duration::from_millis(delay)).await;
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

fn set_subscription(
    db: &Connection,
    id: &str,
    name: &str,
    enabled: bool,
    avatar_url: Option<&str>,
) -> Result<(), String> {
    if !valid_channel_id(id) {
        return Err("This artist does not have a valid YouTube channel ID".into());
    }
    if enabled {
        let name: String = name.trim().chars().take(200).collect();
        let name = if name.is_empty() { id } else { &name };
        db.execute(
            "INSERT OR IGNORE INTO channel_subscriptions(channel_id,name,generation,subscribed_at,avatar_url)
             VALUES(?1,?2,?3,?4,?5)",
            params![
                id,
                name,
                uuid::Uuid::new_v4().to_string(),
                now(),
                avatar_url.and_then(crate::artwork::avatar_url),
            ],
        )
        .map_err(err)?;
    } else {
        db.execute(
            "DELETE FROM channel_subscriptions WHERE channel_id=?1",
            [id],
        )
        .map_err(err)?;
    }
    Ok(())
}

// Keep binary data out of the list query, even for large subscription libraries.
fn avatar(db: &Connection, id: &str) -> Result<Option<String>, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    db.query_row(
        "SELECT a.image,c.avatar_url FROM channel_subscriptions c
         LEFT JOIN subscription_avatars a USING(channel_id) WHERE c.channel_id=?1",
        [id],
        |row| {
            if let Some(bytes) = row.get::<_, Option<Vec<u8>>>(0)?
                && let Some(mime) = crate::artwork::avatar_mime(&bytes)
            {
                return Ok(Some(format!(
                    "data:{mime};base64,{}",
                    STANDARD.encode(bytes)
                )));
            }
            Ok(row
                .get::<_, Option<String>>(1)?
                .filter(|url| crate::artwork::avatar_url(url).is_some()))
        },
    )
    .optional()
    .map(Option::flatten)
    .map_err(err)
}

#[tauri::command]
pub(crate) async fn subscription_avatar(
    catalogue: State<'_, Catalogue>,
    channel_id: String,
) -> Result<Option<String>, String> {
    catalogue
        .run(move |catalogue| avatar(&catalogue.connect()?, &channel_id))
        .await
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
        "SELECT channel_id,generation,avatar_url FROM channel_subscriptions WHERE next_check<=?1
         AND (SELECT next_request FROM subscription_preferences WHERE id=1)<=?1
         ORDER BY next_check,channel_id LIMIT 1",
        [timestamp],
        |row| {
            Ok(Pending {
                id: row.get(0)?,
                generation: row.get(1)?,
                avatar_url: row.get(2)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

fn finish_check(
    db: &mut Connection,
    channel: &Pending,
    result: Result<ChannelNews, String>,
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
            "UPDATE channel_subscriptions SET next_check=?3,checked=1,unavailable=?4,avatar_url=coalesce(?5,avatar_url)
         WHERE channel_id=?1 AND generation=?2",
            params![
                channel.id,
                channel.generation,
                timestamp + if result.is_ok() { DAY } else { RETRY },
                result.is_err(),
                result.as_ref().ok().and_then(|news| news.avatar_url.as_deref())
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
        if let Ok(news) = result {
            if let Some(image) = news.avatar {
                tx.execute(
                    "INSERT INTO subscription_avatars(channel_id,image) VALUES(?1,?2)
                     ON CONFLICT(channel_id) DO UPDATE SET image=excluded.image
                     WHERE image<>excluded.image",
                    params![channel.id, image],
                )
                .map_err(err)?;
            }
            let mut insert = tx.prepare_cached(
                "INSERT INTO subscription_uploads(channel_id,video_id,published_at,duration,track)
                 VALUES(?1,?2,?3,?4,?5) ON CONFLICT(channel_id,video_id) DO UPDATE SET
                 duration=excluded.duration,track=excluded.track"
            ).map_err(err)?;
            for upload in news.uploads {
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
    avatar_url: Option<String>,
) -> Result<(), String> {
    catalogue
        .run(move |catalogue| {
            set_subscription(
                &catalogue.connect()?,
                &channel_id,
                &name,
                enabled,
                avatar_url.as_deref(),
            )
        })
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
    use crate::youtube_resolver::subscriptions::ChannelUpload;
    use tempfile::tempdir;

    fn snapshot(uploads: Vec<ChannelUpload>) -> ChannelNews {
        ChannelNews {
            uploads,
            avatar: None,
            avatar_url: None,
        }
    }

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
        set_subscription(&db, SECOND, "New", true, None).unwrap();
        db.execute(
            "UPDATE channel_subscriptions SET subscribed_at=123 WHERE channel_id=?1",
            [SECOND],
        )
        .unwrap();
        set_subscription(&db, SECOND, "New again", true, None).unwrap();
        let list = channels(&db).unwrap();
        assert_eq!(list[0].channel_id, SECOND);
        assert_eq!(list[0].name, "New");
        assert_eq!(list[0].subscribed_at, Some(123));
        assert_eq!(list[1].subscribed_at, None);
        set_subscription(&db, SECOND, "", false, None).unwrap();
        assert_eq!(channels(&db).unwrap()[0].channel_id, FIRST);
    }

    #[test]
    fn backfills_once_without_resetting_cooldowns_or_existing_channel_data() {
        let dir = tempdir().unwrap();
        let cat = Catalogue::new(dir.path()).unwrap();
        let mut db = cat.connect().unwrap();
        Subscriptions::install(&cat).unwrap();
        set_subscription(&db, FIRST, "First", true, None).unwrap();
        set_subscription(&db, SECOND, "Second", true, None).unwrap();
        let first = pending(&db, START).unwrap().unwrap();
        finish_check(
            &mut db,
            &first,
            Ok(snapshot(vec![upload("aaaaaaaaaaa", START, 120.0)])),
            START,
        )
        .unwrap();
        let second = pending(&db, START + COOLDOWN).unwrap().unwrap();
        finish_check(
            &mut db,
            &second,
            Err("YouTube HTTP 429".into()),
            START + COOLDOWN,
        )
        .unwrap();
        let original = channels(&db).unwrap();
        db.execute_batch(
            "DROP TABLE subscription_avatars;
            ALTER TABLE channel_subscriptions DROP COLUMN avatar_url;",
        )
        .unwrap();
        Subscriptions::install(&cat).unwrap();
        let after = START + COOLDOWN + RETRY;
        assert!(pending(&db, after - 1).unwrap().is_none());
        let old = pending(&db, after).unwrap().unwrap();
        assert_eq!(old.generation, first.generation);
        assert_eq!(
            channels(&db).unwrap()[0].subscribed_at,
            original[0].subscribed_at
        );
        assert_eq!(news(&cat, 0, PAGE_SIZE, after).unwrap().uploads.len(), 1);
        finish_check(&mut db, &old, Ok(snapshot(vec![])), after).unwrap();
        Subscriptions::install(&cat).unwrap();
        assert_eq!(pending(&db, after + COOLDOWN).unwrap().unwrap().id, SECOND);
    }

    #[test]
    fn caches_photos_per_channel_across_restarts_and_ignores_late_updates() {
        let dir = tempdir().unwrap();
        let cat = Catalogue::new(dir.path()).unwrap();
        Subscriptions::install(&cat).unwrap();
        let mut db = cat.connect().unwrap();
        let url = "https://yt3.googleusercontent.com/first";
        set_subscription(&db, FIRST, "First", true, Some(url)).unwrap();
        set_subscription(
            &db,
            SECOND,
            "Second",
            true,
            Some("https://invalid.example/logo"),
        )
        .unwrap();
        assert_eq!(avatar(&db, FIRST).unwrap().as_deref(), Some(url));
        assert!(avatar(&db, SECOND).unwrap().is_none());
        let first = pending(&db, START).unwrap().unwrap();
        let photo = |bytes: &[u8]| ChannelNews {
            avatar: Some(bytes.to_vec()),
            ..snapshot(vec![])
        };
        let small = include_bytes!("../icons/32x32.png");
        let large = include_bytes!("../icons/128x128.png");
        finish_check(&mut db, &first, Ok(photo(small)), START).unwrap();
        let second = pending(&db, START + COOLDOWN).unwrap().unwrap();
        finish_check(&mut db, &second, Ok(photo(large)), START + COOLDOWN).unwrap();
        drop(db);
        let reopened = Catalogue::new(dir.path()).unwrap();
        Subscriptions::install(&reopened).unwrap();
        let mut db = reopened.connect().unwrap();
        let saved = avatar(&db, FIRST).unwrap().unwrap();
        let other = avatar(&db, SECOND).unwrap().unwrap();
        assert!(saved.starts_with("data:image/png;base64,"));
        assert_ne!(saved, other);
        finish_check(&mut db, &first, Ok(snapshot(vec![])), START + DAY).unwrap();
        finish_check(&mut db, &first, Err("Offline".into()), START + 2 * DAY).unwrap();
        assert_eq!(avatar(&db, FIRST).unwrap().unwrap(), saved);
        finish_check(&mut db, &first, Ok(photo(large)), START + 3 * DAY).unwrap();
        assert_eq!(avatar(&db, FIRST).unwrap().unwrap(), other);
        set_subscription(&db, FIRST, "", false, None).unwrap();
        set_subscription(&db, FIRST, "Again", true, None).unwrap();
        assert!(!finish_check(&mut db, &first, Ok(photo(small)), START + 4 * DAY).unwrap());
        assert!(avatar(&db, FIRST).unwrap().is_none());
        assert_eq!(avatar(&db, SECOND).unwrap().unwrap(), other);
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
        set_subscription(&db, FIRST, "First", true, None).unwrap();
        set_subscription(&db, FIRST, "Name not overwritten", true, None).unwrap();
        set_subscription(&db, SECOND, "Second", true, None).unwrap();
        let first = pending(&db, START).unwrap().unwrap();
        assert_eq!(first.id, FIRST);
        finish_check(
            &mut db,
            &first,
            Ok(snapshot(vec![
                upload("aaaaaaaaaaa", START - DAY, 70.0),
                upload("bbbbbbbbbbb", START - DAY, 58.0),
                upload("ccccccccccc", START - WINDOW - 1, 80.0),
                upload("ddddddddddd", START + 1, 80.0),
                upload("eeeeeeeeeee", START - 2, 150.0),
            ])),
            START,
        )
        .unwrap();
        assert!(pending(&db, START + COOLDOWN - 1).unwrap().is_none());
        let second = pending(&db, START + COOLDOWN).unwrap().unwrap();
        assert_eq!(second.id, SECOND);
        finish_check(
            &mut db,
            &second,
            Ok(snapshot(vec![upload("aaaaaaaaaaa", START - DAY, 70.0)])),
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
        set_subscription(&db, FIRST, "First", true, None).unwrap();
        set_subscription(&db, SECOND, "Second", true, None).unwrap();
        let old = pending(&db, START).unwrap().unwrap();
        set_subscription(&db, FIRST, "", false, None).unwrap();
        assert!(!subscribed(&db, FIRST).unwrap());
        set_subscription(&db, FIRST, "First again", true, None).unwrap();
        assert!(
            !finish_check(
                &mut db,
                &old,
                Ok(snapshot(vec![upload("aaaaaaaaaaa", START, 120.0),])),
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
