#[cfg(any(target_os = "windows", target_os = "linux"))]
use super::RETENTION_MS;
use super::tagging::{TrackTags, VERSION as TAG_VERSION};
use super::{PROFILE, Result};
use crate::persistence::err;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::{catalogue::Catalogue, persistence::now};
#[cfg(any(target_os = "windows", target_os = "linux"))]
use rusqlite::TransactionBehavior;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::path::PathBuf;

#[cfg(any(target_os = "windows", target_os = "linux"))]
const TAG_SCAN: &str = "recommendationTagScanVersion";

pub(crate) fn install(db: &mut Connection) -> Result<()> {
    let tx = db.transaction().map_err(err)?;
    let has_removal_cleanup: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='feature_collection_remove')",
        [],
        |row| row.get(0),
    ).map_err(err)?;
    tx.execute_batch(include_str!("schema.sql")).map_err(err)?;
    if !tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('feature_jobs') WHERE name='tag_only')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(err)?
    {
        tx.execute_batch("ALTER TABLE feature_jobs ADD COLUMN tag_only INTEGER NOT NULL DEFAULT 0")
            .map_err(err)?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS feature_job_tag_audio ON feature_jobs(profile,audio_sha)
         WHERE tag_only=1 AND audio_sha IS NOT NULL",
    )
    .map_err(err)?;
    if !has_removal_cleanup {
        tx.execute_batch(
            "DELETE FROM feature_jobs WHERE youtube_id IN (SELECT youtube_id FROM tracks WHERE removed=1);
             DELETE FROM feature_links WHERE youtube_id IN (SELECT youtube_id FROM tracks WHERE removed=1);
             DELETE FROM feature_sources WHERE youtube_id IN (SELECT youtube_id FROM tracks WHERE removed=1);",
        )
        .map_err(err)?;
    }
    tx.execute(
        "INSERT INTO feature_scan(singleton,profile) VALUES(1,?1)
        ON CONFLICT(singleton) DO UPDATE SET profile=excluded.profile,cursor='',manual=0,finished=0
        WHERE feature_scan.profile!=excluded.profile",
        [PROFILE],
    )
    .map_err(err)?;
    tx.execute(
        "UPDATE feature_jobs SET state='ready' WHERE state='running'",
        [],
    )
    .map_err(err)?;
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    recover_disk_failures(&tx)?;
    tx.commit().map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn recover_disk_failures(db: &Connection) -> Result<()> {
    let mut query = db
        .prepare(
            "SELECT youtube_id,error FROM feature_jobs
                  WHERE profile=?1 AND state='failed' AND error IS NOT NULL",
        )
        .map_err(err)?;
    let failed = query
        .query_map([PROFILE], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(err)?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(err)?;
    for (id, error) in failed {
        if is_disk_full(&error) {
            db.execute(
                "UPDATE feature_jobs SET state='ready',retry_at=0,attempts=0
                 WHERE youtube_id=?1 AND profile=?2",
                params![id, PROFILE],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Counts {
    ready: i64,
    waiting: i64,
    running: i64,
    failed: i64,
    extracted: i64,
    scanning: bool,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn counts(db: &Connection, timestamp: i64, tagging: bool) -> Result<Counts> {
    db.query_row(
        "SELECT
        (SELECT count(*) FROM feature_jobs WHERE profile=?1 AND state='ready' AND (?3 OR tag_only=0)),
        (SELECT count(*) FROM feature_jobs WHERE profile=?1 AND state='waiting' AND (?3 OR tag_only=0)),
        (SELECT count(*) FROM feature_jobs WHERE profile=?1 AND state='running' AND (?3 OR tag_only=0)),
        (SELECT count(*) FROM feature_jobs WHERE profile=?1 AND state='failed' AND (?3 OR tag_only=0)),
        (SELECT count(*) FROM feature_links WHERE profile=?1 AND (expires IS NULL OR expires>?2)),
        EXISTS(SELECT 1 FROM feature_scan WHERE finished=0)",
        params![PROFILE, timestamp, tagging],
        |r| {
            Ok(Counts {
                ready: r.get(0)?,
                waiting: r.get(1)?,
                running: r.get(2)?,
                failed: r.get(3)?,
                extracted: r.get(4)?,
                scanning: r.get(5)?,
            })
        },
    )
    .map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RetainedExtraction {
    id: String,
    title: String,
    artist: String,
    expires: Option<i64>,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RetainedExtractions {
    items: Vec<RetainedExtraction>,
    next_cursor: Option<String>,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn retained(
    db: &Connection,
    after: Option<&str>,
    time: i64,
) -> Result<RetainedExtractions> {
    const PAGE_SIZE: usize = 50;
    let mut items = db
        .prepare(
            "SELECT l.youtube_id,t.title,t.artist,coalesce(l.expires,d.membership_lost+?4)
            FROM feature_links l JOIN tracks t USING(youtube_id)
            LEFT JOIN feature_dirty d USING(youtube_id)
            WHERE l.youtube_id>?1 AND l.profile=?2 AND (t.in_library=0 OR t.removed=1)
              AND (l.expires IS NULL OR l.expires>?3)
            ORDER BY l.youtube_id LIMIT ?5",
        )
        .map_err(err)?
        .query_map(
            params![
                after.unwrap_or(""),
                PROFILE,
                time,
                RETENTION_MS,
                (PAGE_SIZE + 1) as i64
            ],
            |r| {
                Ok(RetainedExtraction {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    expires: r.get(3)?,
                })
            },
        )
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    let next_cursor = if items.len() > PAGE_SIZE {
        items.truncate(PAGE_SIZE);
        items.last().map(|item| item.id.clone())
    } else {
        None
    };
    Ok(RetainedExtractions { items, next_cursor })
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn delete_retained(db: &mut Connection, id: Option<&str>, time: i64) -> Result<usize> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let deleted = tx
        .execute(
            "INSERT INTO feature_exclusions(youtube_id,profile)
        SELECT l.youtube_id,l.profile FROM feature_links l JOIN tracks t USING(youtube_id)
        WHERE l.profile=?1 AND (?2 IS NULL OR l.youtube_id=?2) AND (t.in_library=0 OR t.removed=1)
          AND (l.expires IS NULL OR l.expires>?3)
        ON CONFLICT(youtube_id,profile) DO NOTHING",
            params![PROFILE, id, time],
        )
        .map_err(err)?;
    if deleted > 0 {
        tx.execute(
            "DELETE FROM feature_jobs WHERE (youtube_id,profile) IN
            (SELECT youtube_id,profile FROM feature_exclusions WHERE profile=?1 AND (?2 IS NULL OR youtube_id=?2))",
            params![PROFILE, id],
        ).map_err(err)?;
        tx.execute(
            "DELETE FROM feature_links WHERE (youtube_id,profile) IN
            (SELECT youtube_id,profile FROM feature_exclusions WHERE profile=?1 AND (?2 IS NULL OR youtube_id=?2))",
            params![PROFILE, id],
        ).map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(deleted)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn request_scan(db: &Connection) -> Result<()> {
    db.execute(
        "UPDATE feature_scan SET cursor='',finished=0,manual=1
                WHERE finished=1 OR manual=0",
        [],
    )
    .map_err(err)?;
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) fn interaction(db: &Connection, id: &str, timestamp: i64) -> Result<()> {
    db.execute_batch("SAVEPOINT feature_interaction")
        .map_err(err)?;
    let result = (|| {
        db.execute("INSERT INTO feature_sources(youtube_id,last_interaction)
            SELECT youtube_id,?2 FROM tracks WHERE youtube_id=?1 AND removed=0
            ON CONFLICT(youtube_id) DO UPDATE SET last_interaction=max(coalesce(last_interaction,0),excluded.last_interaction)",
            params![id,timestamp]).map_err(err)?;
        db.execute("INSERT OR IGNORE INTO feature_dirty(youtube_id) SELECT youtube_id FROM tracks WHERE youtube_id=?1 AND removed=0",
            [id]).map_err(err)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = db.execute_batch("ROLLBACK TO feature_interaction");
    }
    db.execute_batch("RELEASE feature_interaction")
        .map_err(err)?;
    result
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn maintain(catalogue: &Catalogue, timestamp: i64, tagging: bool) -> Result<bool> {
    const BATCH: i64 = 48;
    let mut db = catalogue.connect()?;
    let scan_version = super::settings::get(&db, TAG_SCAN)?;
    let start_tag_scan = tagging && scan_version.as_deref() != Some(TAG_VERSION);
    let forget_tag_scan = !tagging && scan_version.is_some();
    let changed: bool = db
        .query_row(
            "SELECT
        EXISTS(SELECT 1 FROM feature_scan WHERE finished=0)
        OR EXISTS(SELECT 1 FROM feature_dirty)
        OR EXISTS(SELECT 1 FROM feature_orphans)
        OR EXISTS(SELECT 1 FROM feature_links WHERE expires<=?1)",
            [timestamp],
            |row| row.get(0),
        )
        .map_err(err)?;
    if !changed && !start_tag_scan && !forget_tag_scan {
        return Ok(false);
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    if start_tag_scan {
        // Preserve a manual scan's retention policy if a check is already in progress.
        tx.execute("UPDATE feature_scan SET cursor='',manual=CASE WHEN finished=1 THEN 0 ELSE manual END,finished=0", [])
            .map_err(err)?;
        super::settings::put(&tx, TAG_SCAN, TAG_VERSION)?;
    } else if forget_tag_scan {
        tx.execute("DELETE FROM settings WHERE key=?1", [TAG_SCAN])
            .map_err(err)?;
    }
    let (cursor, manual, finished): (String, bool, bool) = tx
        .query_row(
            "SELECT cursor,manual,finished FROM feature_scan WHERE singleton=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(err)?;
    let dirty = tx
        .prepare(
            "SELECT youtube_id,membership_lost FROM feature_dirty ORDER BY youtube_id LIMIT ?1",
        )
        .map_err(err)?
        .query_map([BATCH], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))
        })
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    for (id, lost) in &dirty {
        reconcile(catalogue, &tx, id, *lost, false, timestamp, tagging)?;
        tx.execute("DELETE FROM feature_dirty WHERE youtube_id=?1", [id])
            .map_err(err)?;
    }
    if !finished {
        let ids = tx.prepare("SELECT youtube_id FROM (
            SELECT youtube_id FROM (SELECT youtube_id FROM tracks WHERE youtube_id>?1 AND in_library=1 ORDER BY youtube_id LIMIT ?2)
            UNION SELECT youtube_id FROM (SELECT youtube_id FROM assets WHERE youtube_id>?1 ORDER BY youtube_id LIMIT ?2)
            UNION SELECT youtube_id FROM (SELECT youtube_id FROM feature_links WHERE youtube_id>?1 AND profile=?3 ORDER BY youtube_id LIMIT ?2))
            ORDER BY youtube_id LIMIT ?2").map_err(err)?
            .query_map(params![cursor,BATCH,PROFILE], |r| r.get::<_, String>(0)).map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        for id in &ids {
            reconcile(catalogue, &tx, id, None, manual, timestamp, tagging)?;
        }
        tx.execute(
            "UPDATE feature_scan SET cursor=?1,finished=?2",
            params![ids.last().unwrap_or(&cursor), ids.len() < BATCH as usize],
        )
        .map_err(err)?;
    }
    // Let manual checks renew still-present links before garbage collection removes them.
    let mut more_orphans = false;
    if finished || !manual {
        tx.execute("DELETE FROM feature_links WHERE (youtube_id,profile) IN (
            SELECT youtube_id,profile FROM feature_links WHERE expires<=?1 ORDER BY expires LIMIT ?2)",
            params![timestamp,BATCH]).map_err(err)?;
        tx.execute(
            "DELETE FROM feature_payloads WHERE (audio_sha,profile) IN (
            SELECT audio_sha,profile FROM (
                SELECT audio_sha,profile FROM feature_orphans ORDER BY audio_sha,profile LIMIT ?1
            ) AS p WHERE NOT EXISTS(
                SELECT 1 FROM feature_links l WHERE l.profile=p.profile AND l.audio_sha=p.audio_sha
            ))",
            [BATCH],
        )
        .map_err(err)?;
        more_orphans = tx
            .execute(
                "DELETE FROM feature_orphans WHERE (audio_sha,profile) IN (
            SELECT audio_sha,profile FROM feature_orphans ORDER BY audio_sha,profile LIMIT ?1
        )",
                [BATCH],
            )
            .map_err(err)?
            == BATCH as usize;
    }
    tx.commit().map_err(err)?;
    Ok(!finished || dirty.len() == BATCH as usize || more_orphans)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn reconcile(
    catalogue: &Catalogue,
    db: &Connection,
    id: &str,
    lost: Option<i64>,
    manual: bool,
    timestamp: i64,
    tagging: bool,
) -> Result<()> {
    let Some((member, false)) = membership(db, id)? else {
        return Ok(());
    };
    if !member
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM feature_exclusions WHERE youtube_id=?1 AND profile=?2)",
            params![id, PROFILE],
            |row| row.get::<_, bool>(0),
        ).map_err(err)?
    {
        return Ok(());
    }
    let current = catalogue
        .storage()
        .available_on(db, id)?
        .map(|(asset, _)| asset.sha256);
    let link: Option<(String, Option<i64>)> = db
        .query_row(
            "SELECT audio_sha,expires FROM feature_links WHERE youtube_id=?1 AND profile=?2",
            params![id, PROFILE],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(err)?;
    if let Some(sha) = &current {
        db.execute("INSERT INTO feature_sources(youtube_id,cache_sha,first_cached) VALUES(?1,?2,?3)
            ON CONFLICT(youtube_id) DO UPDATE SET cache_sha=excluded.cache_sha,first_cached=excluded.first_cached
            WHERE feature_sources.cache_sha IS NOT excluded.cache_sha", params![id,sha,timestamp]).map_err(err)?;
    }
    let (interaction, cached): (Option<i64>, Option<i64>) = db
        .query_row(
            "SELECT last_interaction,first_cached FROM feature_sources WHERE youtube_id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(err)?
        .unwrap_or_default();
    let existing_expiry = link.as_ref().and_then(|(_, expiry)| *expiry);
    let prior = existing_expiry.map(|expiry| expiry - RETENTION_MS);
    let anchor = [interaction, lost, prior, cached]
        .into_iter()
        .flatten()
        .max();
    let expires = (!member).then(|| {
        if lost.is_some()
            || link.as_ref().is_some_and(|(_, expiry)| expiry.is_none())
            || (manual
                && existing_expiry.is_none_or(|expiry| expiry <= timestamp)
                && (link.is_some() || current.is_some()))
        {
            timestamp + RETENTION_MS
        } else {
            anchor.unwrap_or(timestamp) + RETENTION_MS
        }
    });
    if !member
        && manual
        && current.is_some()
        && existing_expiry.is_none_or(|time| time <= timestamp)
    {
        db.execute(
            "UPDATE feature_sources SET first_cached=?2 WHERE youtube_id=?1",
            params![id, timestamp],
        )
        .map_err(err)?;
    }
    let complete = link
        .as_ref()
        .is_some_and(|(sha, _)| current.as_ref().is_none_or(|current| current == sha));
    // A new asset must be analysed before it can represent this YouTube ID in ranking.
    if link.is_some() && !complete && expires.is_none_or(|expiry| expiry > timestamp) {
        db.execute(
            "DELETE FROM feature_links WHERE youtube_id=?1 AND profile=?2",
            params![id, PROFILE],
        )
        .map_err(err)?;
    } else if link.is_some() && existing_expiry != expires {
        db.execute(
            "UPDATE feature_links SET expires=?3 WHERE youtube_id=?1 AND profile=?2",
            params![id, PROFILE, expires],
        )
        .map_err(err)?;
    }
    if (!member && current.is_none()) || expires.is_some_and(|expiry| expiry <= timestamp) {
        db.execute(
            "DELETE FROM feature_jobs WHERE youtube_id=?1 AND profile=?2",
            params![id, PROFILE],
        )
        .map_err(err)?;
        return Ok(());
    }
    let tag_only = if complete {
        true
    } else if let Some(sha) = &current {
        link_payload(db, id, sha, expires)?
    } else {
        false
    };
    if tag_only && !tagging {
        // Keep persisted tagging jobs dormant when running with an older model package.
        db.execute(
            "DELETE FROM feature_jobs WHERE youtube_id=?1 AND profile=?2 AND tag_only=0",
            params![id, PROFILE],
        )
        .map_err(err)?;
        return Ok(());
    }
    let linked_sha = current
        .as_deref()
        .or_else(|| link.as_ref().map(|(sha, _)| sha.as_str()));
    if tag_only && has_tags(db, linked_sha.ok_or("Missing linked audio for tagging")?)? {
        db.execute(
            "DELETE FROM feature_jobs WHERE youtube_id=?1 AND profile=?2",
            params![id, PROFILE],
        )
        .map_err(err)?;
        return Ok(());
    }
    db.execute("INSERT INTO feature_jobs(youtube_id,profile,audio_sha,state,tag_only) VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(youtube_id,profile) DO UPDATE SET audio_sha=excluded.audio_sha,state=excluded.state,
            tag_only=excluded.tag_only,attempts=0,retry_at=0,error=NULL
        WHERE feature_jobs.audio_sha IS NOT excluded.audio_sha OR feature_jobs.tag_only!=excluded.tag_only
            OR (feature_jobs.state='failed' AND ?6)",
        params![id,PROFILE,current,if current.is_some() {"ready"} else {"waiting"},tag_only,manual]).map_err(err)?;
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn membership(db: &Connection, id: &str) -> Result<Option<(bool, bool)>> {
    db.query_row(
        "SELECT in_library,removed FROM tracks WHERE youtube_id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(err)
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum VocalPresence {
    Unknown,
    Instrumental,
    Present,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrackDetails {
    arousal: f64,
    vocal_presence: VocalPresence,
    tags: Option<TrackTags>,
}

pub(super) fn track_details(db: &Connection, id: &str, time: i64) -> Result<Option<TrackDetails>> {
    db.query_row(
        "SELECT p.arousal,p.vocal_class,tags.tags
         FROM feature_links l JOIN feature_payloads p USING(audio_sha,profile)
         JOIN tracks t ON t.youtube_id=l.youtube_id AND t.removed=0
         LEFT JOIN feature_tags tags ON tags.audio_sha=l.audio_sha AND tags.profile=l.profile
           AND tags.version=?3
         LEFT JOIN assets a ON a.youtube_id=l.youtube_id
         WHERE l.youtube_id=?1 AND l.profile=?2 AND (l.expires IS NULL OR l.expires>?4)
           AND (a.youtube_id IS NULL OR json_extract(a.json,'$.sha256')=l.audio_sha)",
        params![id, PROFILE, TAG_VERSION, time],
        |r| {
            Ok((
                r.get(0)?,
                r.get::<_, u8>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        },
    )
    .optional()
    .map_err(err)?
    .map(|(arousal, class, tags)| {
        let vocal_presence = match class {
            1 => VocalPresence::Instrumental,
            2 => VocalPresence::Present,
            _ => VocalPresence::Unknown,
        };
        let tags = tags
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(err)?;
        Ok(TrackDetails {
            arousal,
            vocal_presence,
            tags,
        })
    })
    .transpose()
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn has_tags(db: &Connection, sha: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM feature_tags WHERE audio_sha=?1 AND profile=?2 AND version=?3)",
        params![sha, PROFILE, TAG_VERSION], |r| r.get(0),
    ).map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn link_payload(db: &Connection, id: &str, sha: &str, expires: Option<i64>) -> Result<bool> {
    Ok(db.execute("INSERT INTO feature_links(youtube_id,profile,audio_sha,expires)
        SELECT ?1,profile,audio_sha,?4 FROM feature_payloads WHERE audio_sha=?3 AND profile=?2
        ON CONFLICT(youtube_id,profile) DO UPDATE SET audio_sha=excluded.audio_sha,expires=excluded.expires",
        params![id,PROFILE,sha,expires]).map_err(err)? != 0)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Job {
    pub id: String,
    pub sha: Option<String>,
    pub temporary: bool,
    pub tag_only: bool,
    pub(crate) attempts: u32,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn waiting_for_connection(db: &Connection, tagging: bool) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM feature_jobs WHERE profile=?1 AND state='ready'
           AND (?2 OR tag_only=0) AND (error='Waiting for connection'
           OR (NOT ?3 AND audio_sha IS NULL AND temporary=1)))",
        params![PROFILE, tagging, crate::network::online()],
        |row| row.get(0),
    )
    .map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn ready(db: &Connection, timestamp: i64, tagging: bool) -> Result<u64> {
    db.query_row(
        "SELECT count(*) FROM feature_jobs WHERE profile=?1 AND state='ready' AND retry_at<=?2 AND (?3 OR tag_only=0)
          AND (?4 OR audio_sha IS NOT NULL OR temporary=0)",
        params![PROFILE, timestamp, tagging, crate::network::online()],
        |r| Ok(r.get::<_, i64>(0)? as u64),
    )
    .map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn claim(db: &Connection, timestamp: i64, tagging: bool) -> Result<Option<Job>> {
    db.query_row(
        "UPDATE feature_jobs SET state='running' WHERE profile=?1 AND youtube_id=(
        SELECT j.youtube_id FROM feature_jobs j JOIN tracks t USING(youtube_id)
        WHERE j.profile=?1 AND j.state='ready' AND j.retry_at<=?2 AND (?3 OR j.tag_only=0)
          AND (?4 OR j.audio_sha IS NOT NULL OR j.temporary=0)
        ORDER BY (j.audio_sha IS NULL) ASC,j.tag_only ASC,t.in_library DESC,j.retry_at,j.youtube_id LIMIT 1)
        RETURNING youtube_id,audio_sha,temporary,attempts,tag_only",
        params![PROFILE, timestamp, tagging, crate::network::online()],
        |r| {
            Ok(Job {
                id: r.get(0)?,
                sha: r.get(1)?,
                temporary: r.get(2)?,
                attempts: r.get(3)?,
                tag_only: r.get(4)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn request_audio(db: &Connection, id: &str, tagging: bool) -> Result<()> {
    if db
        .execute(
            "UPDATE feature_jobs SET temporary=1,state='ready',retry_at=0,attempts=0,error=NULL
        WHERE youtube_id=?1 AND profile=?2 AND audio_sha IS NULL AND state IN ('waiting','failed') AND (?3 OR tag_only=0)
        AND EXISTS(SELECT 1 FROM tracks WHERE youtube_id=?1 AND in_library=1 AND removed=0)",
            params![id, PROFILE, tagging],
        )
        .map_err(err)?
        == 0
    {
        return Err("This track does not need a temporary audio download".into());
    }
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn is_disk_full(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    [
        "disk space is low",
        "disk is full",
        "disk full",
        "not enough space on the disk",
        "no space left on device",
        "disk quota",
        "enospc",
        "sqlite_full",
        "(os error 28)",
        "(os error 39)",
        "(os error 112)",
    ]
    .iter()
    .any(|needle| error.contains(needle))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn stop_job(db: &Connection, job: &Job, error: Option<&str>) -> Result<()> {
    let disk_full = error.is_some_and(is_disk_full);
    let waiting = job.temporary && error.is_some_and(crate::network::is_transport);
    let attempts = job.attempts + u32::from(error.is_some() && !disk_full && !waiting);
    let next = if disk_full {
        now() + 15_000
    } else if waiting {
        now() + 30_000
    } else if error.is_some() {
        now() + 60_000 * i64::from(attempts)
    } else {
        0
    };
    db.execute(
        "UPDATE feature_jobs SET state=?3,attempts=?4,error=?5,retry_at=?6
       WHERE youtube_id=?1 AND profile=?2 AND state='running' AND audio_sha IS ?7 AND tag_only=?8",
        params![
            job.id,
            PROFILE,
            if attempts >= 3 && !disk_full && !waiting {
                "failed"
            } else {
                "ready"
            },
            attempts,
            if waiting {
                Some("Waiting for connection")
            } else {
                error
            },
            next,
            job.sha,
            job.tag_only
        ],
    )
    .map_err(err)?;
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct QueueRow {
    id: String,
    title: String,
    state: String,
    temporary: bool,
    error: Option<String>,
    tag_only: bool,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn queue(db: &Connection, offset: u32, tagging: bool) -> Result<Vec<QueueRow>> {
    db.prepare_cached("SELECT j.youtube_id,t.title,j.state,j.temporary,j.error,j.tag_only FROM feature_jobs j JOIN tracks t USING(youtube_id)
      WHERE j.profile=?1 AND (?3 OR j.tag_only=0) ORDER BY CASE j.state WHEN 'running' THEN 0 WHEN 'ready' THEN 1 WHEN 'waiting' THEN 2 ELSE 3 END,
      j.youtube_id LIMIT 50 OFFSET ?2").map_err(err)?
      .query_map(params![PROFILE,offset,tagging], |r| Ok(QueueRow{id:r.get(0)?,title:r.get(1)?,state:r.get(2)?,temporary:r.get(3)?,error:r.get(4)?,tag_only:r.get(5)?}))
      .map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) struct Output {
    pub arousal: f32,
    pub vocal_class: u8,
    pub vocal_summary: String,
    pub genre_logits: Vec<u8>,
    pub sections: Vec<u8>,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn publish(
    catalogue: &Catalogue,
    job: &Job,
    sha: &str,
    output: Option<Output>,
    tags: Option<TrackTags>,
) -> Result<()> {
    let _asset_guard = catalogue.storage().lock_assets()?;
    let mut db = catalogue.connect()?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let same_job: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM feature_jobs
        WHERE youtube_id=?1 AND profile=?2 AND state='running' AND audio_sha IS ?3 AND temporary=?4 AND tag_only=?5)",
        params![job.id,PROFILE,job.sha,job.temporary,job.tag_only], |r| r.get(0)).map_err(err)?;
    let Some((member, false)) = membership(&tx, &job.id)? else {
        return Err("The analysis source changed".into());
    };
    let asset = catalogue.storage().available_on(&tx, &job.id)?;
    let expires = if member {
        None
    } else {
        tx.query_row(
            "SELECT max(coalesce(last_interaction,0)+?2,coalesce(first_cached,0)+?2,coalesce(l.expires,0))
            FROM feature_sources s LEFT JOIN feature_links l ON l.youtube_id=s.youtube_id AND l.profile=?3
            WHERE s.youtube_id=?1",
            params![job.id, RETENTION_MS, PROFILE],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .map_err(err)?
    };
    if !same_job
        || (!member && expires.is_none_or(|time| time <= now()))
        || (asset.as_ref().map(|(asset, _)| asset.sha256.as_str()) != Some(sha)
            && !(job.temporary && member && asset.is_none()))
    {
        return Err("The analysis source changed".into());
    }
    if let Some(output) = output {
        tx.execute(
            "INSERT INTO feature_payloads VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(audio_sha,profile) DO NOTHING",
            params![
                sha,
                PROFILE,
                output.arousal,
                output.vocal_class,
                output.vocal_summary,
                output.genre_logits,
                output.sections
            ],
        )
        .map_err(err)?;
    }
    if !link_payload(&tx, &job.id, sha, expires)? {
        return Err("The extracted audio features could not be linked".into());
    }
    if let Some(tags) = tags {
        let json = serde_json::to_string(&tags).map_err(err)?;
        tx.execute(
            "INSERT INTO feature_tags VALUES(?1,?2,?3,?4) ON CONFLICT(audio_sha,profile)
             DO UPDATE SET version=excluded.version,tags=excluded.tags WHERE feature_tags.version!=excluded.version",
            params![sha, PROFILE, TAG_VERSION, json],
        ).map_err(err)?;
        tx.execute(
            "DELETE FROM feature_jobs WHERE profile=?1 AND tag_only=1 AND audio_sha=?2",
            params![PROFILE, sha],
        )
        .map_err(err)?;
    }
    tx.execute(
        "DELETE FROM feature_jobs WHERE youtube_id=?1 AND profile=?2",
        params![job.id, PROFILE],
    )
    .map_err(err)?;
    tx.commit().map_err(err)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) fn durable(catalogue: &Catalogue, id: &str) -> Result<Option<(String, PathBuf)>> {
    Ok(catalogue
        .storage()
        .available_asset(id)?
        .map(|(asset, path)| (asset.sha256, path)))
}

#[cfg(all(test, any(target_os = "windows", target_os = "linux")))]
mod tests {
    use super::*;
    use crate::media_storage::Asset;
    const A: &str = "track000001";
    const B: &str = "track000002";
    fn track(db: &Connection, id: &str, member: bool) {
        let json =
            serde_json::json!({"id":id,"source":"youtube","title":id,"duration":5,"youtubeId":id})
                .to_string();
        db.execute(
            "INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library)
            VALUES(?1,?2,?1,'','',5,?3)",
            params![id, json, member],
        )
        .unwrap();
    }
    fn asset(cat: &Catalogue, db: &Connection, id: &str, sha: &str) {
        let asset = Asset {
            youtube_id: id.into(),
            sha256: sha.into(),
            extension: "wav".into(),
            content_type: "audio/wav".into(),
            bytes: 3,
            pinned: false,
            cover: None,
        };
        let folder = cat.storage().asset_dir(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{sha}.wav")), b"wav").unwrap();
        db.execute(
            "INSERT INTO assets VALUES(?1,?2,0,0)
            ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json",
            params![id, serde_json::to_string(&asset).unwrap()],
        )
        .unwrap();
    }
    fn output() -> Output {
        Output {
            arousal: 4.,
            vocal_class: 0,
            vocal_summary: "{}".into(),
            genre_logits: vec![0; 96],
            sections: vec![0],
        }
    }

    #[test]
    fn track_details_use_current_analysis_even_without_current_tags() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let time = now();
        track(&db, A, false);
        assert_eq!(track_details(&db, A, time).unwrap(), None);

        db.execute(
            "INSERT INTO feature_payloads VALUES('sha',?1,6.25,2,'{}',X'00',X'00')",
            [PROFILE],
        )
        .unwrap();
        db.execute(
            "INSERT INTO feature_links VALUES(?1,?2,'sha',?3)",
            params![A, PROFILE, time + 1],
        )
        .unwrap();
        db.execute(
            "INSERT INTO feature_tags VALUES('sha',?1,'old','{\"genres\":[],\"moods\":[]}')",
            [PROFILE],
        )
        .unwrap();
        let saved = track_details(&db, A, time).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(saved).unwrap(),
            serde_json::json!({"arousal":6.25,"vocalPresence":"present","tags":null})
        );
        db.execute("UPDATE feature_tags SET version=?1", [TAG_VERSION])
            .unwrap();
        db.execute("UPDATE feature_payloads SET vocal_class=1", [])
            .unwrap();
        assert_eq!(
            track_details(&db, A, time).unwrap(),
            Some(TrackDetails {
                arousal: 6.25,
                vocal_presence: VocalPresence::Instrumental,
                tags: Some(TrackTags::default()),
            })
        );
        db.execute("UPDATE feature_payloads SET vocal_class=0", [])
            .unwrap();
        assert_eq!(
            track_details(&db, A, time).unwrap().unwrap().vocal_presence,
            VocalPresence::Unknown
        );
        assert_eq!(track_details(&db, A, time + 1).unwrap(), None);
        asset(&cat, &db, A, &"b".repeat(64));
        assert_eq!(track_details(&db, A, time).unwrap(), None);
    }

    #[test]
    fn upgrades_and_backfills_once_without_removing_saved_features() {
        let root = tempfile::tempdir().unwrap();
        let mut cat = Catalogue::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        let time = now();
        let sha = "a".repeat(64);
        let other_sha = "b".repeat(64);
        let without_local_audio = "track000003";
        for (id, hash) in [(A, &sha), (B, &sha), (without_local_audio, &other_sha)] {
            track(&db, id, true);
            asset(&cat, &db, id, hash);
        }
        while maintain(&cat, time, false).unwrap() {}
        while let Some(job) = claim(&db, time, false).unwrap() {
            publish(
                &cat,
                &job,
                job.sha.as_deref().unwrap(),
                Some(output()),
                None,
            )
            .unwrap();
        }
        db.execute(
            "DELETE FROM assets WHERE youtube_id=?1",
            [without_local_audio],
        )
        .unwrap();
        db.execute_batch(
            "DROP INDEX feature_job_tag_audio; ALTER TABLE feature_jobs DROP COLUMN tag_only; DROP TABLE feature_tags;",
        ).unwrap();
        drop(db);
        cat = Catalogue::new(root.path()).unwrap();
        db = cat.connect().unwrap();

        while maintain(&cat, time, true).unwrap() {}
        assert_eq!(counts(&db, time, true).unwrap().extracted, 3);
        assert_eq!(ready(&db, time, true).unwrap(), 2);
        assert_eq!(ready(&db, time, false).unwrap(), 0);
        assert_eq!(counts(&db, time, true).unwrap().waiting, 1);
        let read_tags = |id| track_details(&db, id, time).unwrap().unwrap().tags;
        assert_eq!(read_tags(A), None);
        let job = claim(&db, time, true).unwrap().unwrap();
        assert!(job.tag_only);
        assert!(!job.temporary);
        publish(&cat, &job, &sha, None, Some(TrackTags::default())).unwrap();
        assert_eq!(ready(&db, time, true).unwrap(), 0);
        assert_eq!(read_tags(A), Some(TrackTags::default()));
        assert_eq!(read_tags(B), Some(TrackTags::default()));
        assert_eq!(read_tags(without_local_audio), None);
        assert_eq!(counts(&db, time, true).unwrap().extracted, 3);

        request_scan(&db).unwrap();
        while maintain(&cat, time, true).unwrap() {}
        assert_eq!(ready(&db, time, true).unwrap(), 0);
        assert_eq!(counts(&db, time, true).unwrap().waiting, 1);
        assert!(request_audio(&db, without_local_audio, false).is_err());
        request_audio(&db, without_local_audio, true).unwrap();
        let job = claim(&db, time, true).unwrap().unwrap();
        assert!(job.temporary);
        assert!(job.tag_only);
        publish(
            &cat,
            &job,
            &other_sha,
            Some(output()),
            Some(TrackTags::default()),
        )
        .unwrap();
        assert_eq!(counts(&db, time, true).unwrap().extracted, 3);
    }

    #[test]
    fn reopens_legacy_disk_failures_but_keeps_permanent_failures() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        for (id, error) in [(A, "database or disk is full"), (B, "Unsupported audio")] {
            track(&db, id, true);
            db.execute(
                "INSERT INTO feature_jobs(youtube_id,profile,state,attempts,error)
                 VALUES(?1,?2,'failed',3,?3)",
                params![id, PROFILE, error],
            )
            .unwrap();
        }
        install(&mut db).unwrap();
        let job = claim(&db, now(), false).unwrap().unwrap();
        assert_eq!(job.id, A);
        assert_eq!(job.attempts, 0);
        assert!(claim(&db, now(), false).unwrap().is_none());
    }
    #[test]
    fn install_replaces_legacy_notification_trigger_and_preserves_pending_membership_loss() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        track(&db, A, true);
        asset(&cat, &db, A, &"a".repeat(64));
        db.execute("UPDATE tracks SET in_library=0 WHERE youtube_id=?1", [A])
            .unwrap();
        let membership_lost = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT membership_lost FROM feature_dirty WHERE youtube_id=?1",
                [A],
                |row| row.get(0),
            )
            .unwrap()
        };
        let lost = membership_lost(&db);
        db.execute_batch(
            "DROP TRIGGER feature_asset_change;
             CREATE TRIGGER feature_asset_change AFTER UPDATE OF json ON assets BEGIN
               INSERT OR IGNORE INTO feature_dirty(youtube_id) VALUES(new.youtube_id);
             END;",
        )
        .unwrap();

        install(&mut db).unwrap();
        asset(&cat, &db, A, &"b".repeat(64));
        assert_eq!(membership_lost(&db), lost);
    }

    #[test]
    fn rejects_invalid_output_without_completing_the_extraction_job() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let timestamp = now();
        let sha = "a".repeat(64);
        track(&db, A, true);
        asset(&cat, &db, A, &sha);
        maintain(&cat, timestamp, false).unwrap();
        let job = claim(&db, timestamp, false).unwrap().unwrap();
        let invalid = Output {
            arousal: f32::NAN,
            ..output()
        };

        assert!(publish(&cat, &job, &sha, Some(invalid), None).is_err());
        let status = counts(&db, timestamp, false).unwrap();
        assert_eq!((status.running, status.extracted), (1, 0));

        publish(&cat, &job, &sha, Some(output()), None).unwrap();
        assert_eq!(counts(&db, timestamp, false).unwrap().extracted, 1);
    }

    #[test]
    fn tracks_membership_hash_recovery_and_reuses_payload() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let time = now();
        track(&db, A, true);
        track(&db, B, false);
        maintain(&cat, time, false).unwrap();
        assert_eq!(counts(&db, time, false).unwrap().waiting, 1);
        let sha = "a".repeat(64);
        asset(&cat, &db, A, &sha);
        asset(&cat, &db, B, &sha);
        maintain(&cat, time, false).unwrap();
        assert_eq!(claim(&db, time, false).unwrap().unwrap().id, A);
        drop(cat);
        let cat = Catalogue::new(root.path()).unwrap();
        let a = claim(&db, time, false).unwrap().unwrap();
        assert_eq!(a.id, A);
        publish(&cat, &a, &sha, Some(output()), None).unwrap();
        interaction(&db, B, time).unwrap();
        maintain(&cat, time, false).unwrap();
        assert_eq!(counts(&db, time, false).unwrap().extracted, 2);
        assert_eq!(ready(&db, time, false).unwrap(), 0);
        db.execute("DELETE FROM assets WHERE youtube_id=?1", [A])
            .unwrap();
        maintain(&cat, time, false).unwrap();
        assert_eq!(counts(&db, time, false).unwrap().extracted, 2);
        let replacement = "b".repeat(64);
        asset(&cat, &db, A, &replacement);
        maintain(&cat, time, false).unwrap();
        let a = claim(&db, time, false).unwrap().unwrap();
        asset(&cat, &db, A, &sha);
        assert!(publish(&cat, &a, &replacement, Some(output()), None).is_err());
        maintain(&cat, time, false).unwrap();
        assert_eq!(counts(&db, time, false).unwrap().extracted, 2);
        maintain(&cat, time + RETENTION_MS + 10, false).unwrap();
        assert_eq!(
            counts(&db, time + RETENTION_MS + 10, false)
                .unwrap()
                .extracted,
            1
        );
        assert_eq!(ready(&db, time + RETENTION_MS + 10, false).unwrap(), 0);
        request_scan(&db).unwrap();
        maintain(&cat, time + RETENTION_MS + 10, false).unwrap();
        assert_eq!(
            counts(&db, time + RETENTION_MS + 10, false)
                .unwrap()
                .extracted,
            2
        );
    }
    #[test]
    fn retained_deletion_survives_scans_and_preserves_shared_collection_features_and_audio() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        let time = now();
        let sha = "a".repeat(64);
        let standalone_sha = "b".repeat(64);
        let third = "track000003";
        for (id, is_member, hash) in [
            (A, true, &sha),
            (B, false, &sha),
            (third, false, &standalone_sha),
        ] {
            track(&db, id, is_member);
            asset(&cat, &db, id, hash);
        }
        maintain(&cat, time, false).unwrap();
        let job = claim(&db, time, false).unwrap().unwrap();
        assert_eq!(job.id, A);
        publish(&cat, &job, &sha, Some(output()), None).unwrap();
        interaction(&db, B, time).unwrap();
        maintain(&cat, time, false).unwrap();
        let job = claim(&db, time, false).unwrap().unwrap();
        assert_eq!(job.id, third);
        publish(&cat, &job, &standalone_sha, Some(output()), None).unwrap();

        let page = retained(&db, None, time).unwrap();
        assert_eq!(
            page.items
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            [B, third]
        );
        assert!(
            page.items
                .iter()
                .all(|row| row.expires.is_some_and(|expires| expires > time))
        );
        assert_eq!(retained(&db, Some(B), time).unwrap().items[0].id, third);
        assert_eq!(delete_retained(&mut db, Some(A), time).unwrap(), 0);
        assert_eq!(delete_retained(&mut db, Some(B), time).unwrap(), 1);
        assert_eq!(retained(&db, None, time).unwrap().items[0].id, third);
        assert_eq!(delete_retained(&mut db, None, time).unwrap(), 1);

        interaction(&db, B, time + 1).unwrap();
        request_scan(&db).unwrap();
        while maintain(&cat, time + 1, false).unwrap() {}
        assert!(retained(&db, None, time + 1).unwrap().items.is_empty());
        assert_eq!(counts(&db, time + 1, false).unwrap().extracted, 1);
        assert_eq!(ready(&db, time + 1, false).unwrap(), 0);
        assert!(cat.storage().available_asset(B).unwrap().is_some());
        assert!(cat.storage().available_asset(third).unwrap().is_some());
        let payloads: i64 = db
            .query_row("SELECT count(*) FROM feature_payloads", [], |r| r.get(0))
            .unwrap();
        assert_eq!(payloads, 1);
        db.execute("UPDATE tracks SET in_library=1 WHERE youtube_id=?1", [B])
            .unwrap();
        maintain(&cat, time + 1, false).unwrap();
        assert_eq!(counts(&db, time + 1, false).unwrap().extracted, 2);
    }

    #[test]
    fn removing_a_collection_track_cancels_claimed_extraction_and_blocks_a_rescan() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let time = now();
        let sha = "a".repeat(64);
        track(&db, A, true);
        asset(&cat, &db, A, &sha);
        maintain(&cat, time, false).unwrap();
        let job = claim(&db, time, false).unwrap().unwrap();
        let saved = cat.get(A).unwrap().unwrap();
        cat.track_batch(vec![saved.clone()], "remove", None)
            .unwrap();
        assert!(queue(&db, 0, false).unwrap().is_empty());
        assert!(publish(&cat, &job, &sha, Some(output()), None).is_err());

        // A fresh playback cache and a manual check still respect the removal.
        asset(&cat, &db, A, &sha);
        interaction(&db, A, time + 1).unwrap();
        request_scan(&db).unwrap();
        while maintain(&cat, time + 1, false).unwrap() {}
        assert!(queue(&db, 0, false).unwrap().is_empty());
        assert!(retained(&db, None, time + 1).unwrap().items.is_empty());

        cat.track_batch(vec![saved], "add", None).unwrap();
        maintain(&cat, time + 2, false).unwrap();
        assert_eq!(claim(&db, time + 2, false).unwrap().unwrap().id, A);
    }

    #[test]
    fn staging_restarts_without_publishing_audio() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        track(&db, A, true);
        maintain(&cat, now(), false).unwrap();
        request_audio(&db, A, false).unwrap();
        assert!(request_audio(&db, A, false).is_err());
        let job = claim(&db, now(), false).unwrap().unwrap();
        assert!(job.temporary);
        let file = cat.storage().stage_analysis().unwrap().keep().unwrap();
        drop(file.0);
        let cat = Catalogue::new(root.path()).unwrap();
        assert!(!file.1.exists());
        let job = claim(&db, now(), false).unwrap().unwrap();
        publish(&cat, &job, &"a".repeat(64), Some(output()), None).unwrap();
        assert!(cat.storage().available_asset(A).unwrap().is_none());
        assert_eq!(counts(&db, now(), false).unwrap().extracted, 1);
    }
}
