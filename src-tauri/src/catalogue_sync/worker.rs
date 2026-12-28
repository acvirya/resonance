use super::{
    HISTORY_LOST, PreviewProgress, Result,
    drive::{File, Remote},
    err, store,
};
use crate::catalogue::Catalogue;
use futures_util::{StreamExt, stream};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use std::{collections::HashSet, sync::Arc};
use tokio_util::sync::CancellationToken;

const BACKUP_PATCHES: i64 = 200;
const INITIAL_READ_CONCURRENCY: usize = 4;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Counts {
    #[serde(skip)]
    pub has_batches: bool,
    #[serde(skip)]
    pub removals: std::collections::BTreeMap<String, Vec<String>>,
    pub tracks: i64,
    pub favorites: i64,
    pub playlists: i64,
    pub edits: i64,
}

pub(super) fn counts(catalogue: &Catalogue) -> Result<Counts> {
    let db = catalogue.connect()?;
    let removals = store::pending_removals(&db)?;
    db.query_row(
        "SELECT (SELECT count(*) FROM tracks WHERE in_library=1),
          (SELECT count(*) FROM tracks WHERE in_library=1 AND favorite=1),
          (SELECT count(*) FROM playlists),
          (SELECT count(*) FROM tracks WHERE in_library=1 AND edited=1),
          EXISTS(SELECT 1 FROM sync_files WHERE name LIKE '%batch-%')",
        [],
        |r| {
            Ok(Counts {
                has_batches: r.get(4)?,
                removals,
                tracks: r.get(0)?,
                favorites: r.get(1)?,
                playlists: r.get(2)?,
                edits: r.get(3)?,
            })
        },
    )
    .map_err(err)
}

// A Drive account may have separate appDataFolders for different OAuth projects.
// Before trusting an incremental cursor, verify a batch in this authorization.
pub(super) async fn verify_anchor(catalogue: &Catalogue, remote: &impl Remote) -> Result<()> {
    let anchor = catalogue
        .run(|cat| {
            cat.connect()?
                .query_row(
                    "SELECT id,digest FROM sync_files WHERE name LIKE '%batch-%'
             AND (SELECT cursor FROM sync_state WHERE row=1) IS NOT NULL LIMIT 1",
                    [],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(err)
        })
        .await?;
    if let Some((id, digest)) = anchor {
        let body = remote.read(&id).await?;
        if store::hash(body.as_bytes()) != digest {
            return Err(HISTORY_LOST.into());
        }
    }
    Ok(())
}

fn sync_file(name: &str) -> Result<bool> {
    if name.starts_with(store::PREFIX)
        || name.starts_with(store::REVOCATION)
        || name.starts_with(store::RECONNECTED)
    {
        Ok(true)
    } else if name.starts_with("resonance-catalogue-") {
        Err("Google Drive contains a catalogue sync format that requires a newer Resonance version.".into())
    } else {
        Ok(false)
    }
}

async fn stage_file(
    catalogue: &Catalogue,
    remote: &impl Remote,
    file: File,
    on_read: &mut impl FnMut(),
) -> Result<()> {
    if file.trashed || !sync_file(&file.name)? {
        return missing(catalogue, file.id).await;
    }
    let body = remote.read(&file.id).await?;
    stage_body(catalogue, file, body).await?;
    on_read();
    Ok(())
}

async fn stage_body(catalogue: &Catalogue, file: File, body: String) -> Result<()> {
    catalogue
        .run(move |cat| store::stage(&mut cat.connect()?, &file.id, &file.name, &body))
        .await
}

async fn missing(catalogue: &Catalogue, id: String) -> Result<()> {
    catalogue
        .run(move |cat| {
            if store::known_file(&cat.connect()?, &id)?.is_some() {
                return Err(HISTORY_LOST.into());
            }
            Ok(())
        })
        .await
}

async fn initial(
    catalogue: &Catalogue,
    remote: &impl Remote,
    cancel: &CancellationToken,
    on_read: &mut impl FnMut(),
) -> Result<String> {
    let start = remote.start().await?;
    let known: HashSet<String> = catalogue
        .run(|cat| {
            let db = cat.connect()?;
            let mut stmt = db.prepare("SELECT id FROM sync_files").map_err(err)?;
            stmt.query_map([], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<rusqlite::Result<HashSet<_>>>()
                .map_err(err)
        })
        .await?;
    let mut seen = HashSet::new();
    let mut cursors = HashSet::new();
    let mut token = None;
    loop {
        if cancel.is_cancelled() {
            return Err("Catalogue sync cancelled".into());
        }
        let page = remote.list(token.as_deref()).await?;
        let mut files = Vec::with_capacity(page.files.len());
        for file in page.files {
            if !file.trashed && sync_file(&file.name)? && seen.insert(file.id.clone()) {
                files.push(file);
            }
        }
        let downloads = stream::iter(files)
            .map(|file| async move {
                let body = remote.read(&file.id).await?;
                Ok::<_, String>((file, body))
            })
            .buffered(INITIAL_READ_CONCURRENCY);
        tokio::pin!(downloads);
        while let Some(download) = downloads.next().await {
            if cancel.is_cancelled() {
                return Err("Catalogue sync cancelled".into());
            }
            let (file, body) = download?;
            stage_body(catalogue, file, body).await?;
            on_read();
        }
        match page.next_page_token {
            Some(next) if cursors.insert(next.clone()) => token = Some(next),
            Some(_) => return Err("Google Drive repeated a listing cursor.".into()),
            None => break,
        }
    }
    if !known.is_subset(&seen) {
        return Err(HISTORY_LOST.into());
    }
    Ok(start)
}

async fn pull(
    catalogue: &Catalogue,
    remote: &impl Remote,
    mut cursor: String,
    advance: bool,
    cancel: &CancellationToken,
    on_read: &mut impl FnMut(),
) -> Result<String> {
    let mut cursors = HashSet::from([cursor.clone()]);
    loop {
        if cancel.is_cancelled() {
            return Err("Catalogue sync cancelled".into());
        }
        let changes = remote.changes(&cursor).await?;
        for change in changes.changes {
            if cancel.is_cancelled() {
                return Err("Catalogue sync cancelled".into());
            }
            if change.removed || change.file.is_none() {
                if let Some(id) = change.file_id {
                    missing(catalogue, id).await?;
                }
            } else if let Some(file) = change.file {
                stage_file(catalogue, remote, file, on_read).await?;
            }
        }
        let has_next = changes.next_page_token.is_some();
        let next = changes
            .next_page_token
            .or(changes.new_start_page_token)
            .filter(|s| !s.is_empty())
            .ok_or("Google Drive omitted the changes cursor.")?;
        if has_next && !cursors.insert(next.clone()) {
            return Err("Google Drive repeated a changes cursor.".into());
        }
        cursor = next;
        if advance {
            let next = cursor.clone();
            catalogue
                .run(move |cat| save_cursor(&cat.connect()?, &next))
                .await?;
        }
        if !has_next {
            return Ok(cursor);
        }
    }
}

fn save_cursor(db: &rusqlite::Connection, cursor: &str) -> Result<()> {
    db.execute("UPDATE sync_state SET cursor=?1 WHERE row=1", [cursor])
        .map_err(err)?;
    Ok(())
}

pub(super) async fn preview(
    remote: &impl Remote,
    mut report: impl FnMut(PreviewProgress),
) -> Result<Counts> {
    let mut files = 0;
    report(PreviewProgress::Reading { files });
    let mut on_read = || {
        files += 1;
        if files == 1 || files % 5 == 0 {
            report(PreviewProgress::Reading { files });
        }
    };
    let dir = tempfile::tempdir().map_err(err)?;
    let root = dir.path().to_owned();
    let catalogue = tokio::task::spawn_blocking(move || Catalogue::new(&root))
        .await
        .map_err(err)??;
    let cancel = CancellationToken::new();
    let cursor = initial(&catalogue, remote, &cancel, &mut on_read).await?;
    pull(&catalogue, remote, cursor, false, &cancel, &mut on_read).await?;
    report(PreviewProgress::Applying);
    catalogue
        .run(|cat| {
            store::apply_ready(&cat, &CancellationToken::new(), || {})?;
            let db = cat.connect()?;
            if store::history_incomplete(&db)? {
                return Err(HISTORY_LOST.into());
            }
            if let Some(ack) = store::make_ack(&db)? {
                store::verify_ack(&db, &ack)?;
            }
            counts(&cat)
        })
        .await
}

#[derive(Clone, Copy)]
enum Upload {
    Batch(i64),
    Ack,
}

struct Pending {
    upload: Upload,
    name: String,
    body: String,
    id: Option<String>,
}

async fn upload(catalogue: &Catalogue, remote: &impl Remote, next: Pending) -> Result<()> {
    let Pending {
        upload,
        name,
        body,
        id,
    } = next;
    let id = match id {
        Some(id) => id,
        None => {
            let id = remote.reserve().await?;
            let reserved = id.clone();
            catalogue
                .run(move |cat| {
                    let db = cat.connect()?;
                    match upload {
                        Upload::Batch(seq) => db.execute(
                            "UPDATE sync_outbox SET drive_id=?2 WHERE seq=?1",
                            params![seq, reserved],
                        ),
                        Upload::Ack => db.execute(
                            "UPDATE sync_ack_upload SET drive_id=?1 WHERE row=1",
                            [reserved],
                        ),
                    }
                    .map_err(err)?;
                    Ok(())
                })
                .await?;
            id
        }
    };
    remote.create(&id, &name, &body).await?;
    catalogue
        .run(move |cat| {
            let mut db = cat.connect()?;
            store::stage(&mut db, &id, &name, &body)?;
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(err)?;
            match upload {
                Upload::Batch(seq) => tx.execute("DELETE FROM sync_outbox WHERE seq=?1", [seq]),
                Upload::Ack => {
                    tx.execute("UPDATE sync_state SET ack=?1 WHERE row=1", [body])
                        .map_err(err)?;
                    tx.execute("DELETE FROM sync_ack_upload WHERE row=1", [])
                }
            }
            .map_err(err)?;
            tx.commit().map_err(err)
        })
        .await
}

fn prepare_ack(catalogue: &Catalogue) -> Result<Option<Pending>> {
    let mut db = catalogue.connect()?;
    let tx = db.transaction().map_err(err)?;
    let fresh = store::make_ack(&tx)?;
    if let Some(ack) = &fresh {
        store::verify_ack(&tx, ack)?;
    }
    let existing = tx
        .query_row(
            "SELECT body,drive_id FROM sync_ack_upload WHERE row=1",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()
        .map_err(err)?;
    let (ack, body, id) = if let Some((body, id)) = existing {
        let ack = serde_json::from_str::<store::Ack>(&body).map_err(err)?;
        store::verify_ack(&tx, &ack)?;
        tx.commit().map_err(err)?;
        (ack, body, id)
    } else {
        let Some(ack) = fresh else {
            return Ok(None);
        };
        let body = serde_json::to_string(&ack).map_err(err)?;
        tx.commit().map_err(err)?;
        db.execute(
            "INSERT INTO sync_ack_upload(row,body) VALUES(1,?1)",
            [&body],
        )
        .map_err(err)?;
        (ack, body, None)
    };
    Ok(Some(Pending {
        upload: Upload::Ack,
        name: store::ack_name(&ack.device, ack.revision),
        body,
        id,
    }))
}

pub(super) async fn remove_device(
    catalogue: &Catalogue,
    remote: &impl Remote,
    device: &str,
) -> Result<()> {
    let state = catalogue
        .run(|cat| store::state_on(&cat.connect()?))
        .await?;
    if !state.enabled
        || state.device == device
        || !state.peers.iter().any(|peer| peer.device == device)
    {
        return Err("Select another connected device.".into());
    }
    let (name, body) = store::revocation(device, &state.device);
    let id = remote.reserve().await?;
    remote.create(&id, &name, &body).await?;
    catalogue
        .run(move |cat| store::stage(&mut cat.connect()?, &id, &name, &body))
        .await
}

pub(super) async fn confirm_reconnection(remote: &impl Remote, requests: &[String]) -> Result<()> {
    for request in requests {
        let (name, body) = store::reconnect_receipt(request)?;
        let id = remote.reserve().await?;
        remote.create(&id, &name, &body).await?;
    }
    Ok(())
}

pub(super) async fn exchange(
    catalogue: &Catalogue,
    remote: &impl Remote,
    cancel: CancellationToken,
    on_changed: impl Fn() + Send + Sync + 'static,
) -> Result<()> {
    let cancel_capture = cancel.clone();
    let mut cursor = catalogue
        .run(move |cat| {
            store::capture(&cat, &cancel_capture)?;
            Ok(store::state_on(&cat.connect()?)?.cursor)
        })
        .await?;
    let on_changed = Arc::new(on_changed);
    while !cancel.is_cancelled() {
        let full_scan = cursor.is_none();
        let start = match cursor {
            Some(cursor) => cursor,
            None => initial(catalogue, remote, &cancel, &mut || {}).await?,
        };
        let next = pull(catalogue, remote, start, !full_scan, &cancel, &mut || {}).await?;
        if cancel.is_cancelled() {
            return Ok(());
        }
        let cancel_apply = cancel.clone();
        let on_changed = on_changed.clone();
        let complete = catalogue
            .run(move |cat| {
                let db = cat.connect()?;
                // Check after the entire pull: the receipt can arrive before or after its request.
                let device: String = db.query_row("SELECT device FROM sync_state WHERE row=1", [], |row| row.get(0)).map_err(err)?;
                if store::pending_removals(&db)?.contains_key(&device) {
                    return Err(store::REVOKED.into());
                }
                store::verify_published_ack(&db)?;
                let affected: i64 = db
                    .query_row(
                        "SELECT COALESCE(sum(json_array_length(body,'$.patches')),0) FROM sync_inbox",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(err)?;
                if affected > 0 && (full_scan || affected >= BACKUP_PATCHES) {
                    cat.automatic_backup("before-sync", true)?;
                }
                store::apply_ready(&cat, &cancel_apply, || on_changed())?;
                if cancel_apply.is_cancelled() {
                    return Ok(false);
                }
                if store::history_incomplete(&db)? {
                    if full_scan {
                        return Err(HISTORY_LOST.into());
                    }
                    // Retry with a full listing, including after a restart during recovery.
                    db.execute("UPDATE sync_state SET cursor=NULL WHERE row=1", [])
                        .map_err(err)?;
                    return Ok(false);
                }
                if full_scan {
                    save_cursor(&db, &next)?;
                }
                Ok(true)
            })
            .await?;
        if complete {
            push(catalogue, remote, &cancel).await?;
            if cancel.is_cancelled() {
                return Ok(());
            }
            return super::events::exchange(catalogue, remote, &cancel).await;
        }
        cursor = None;
    }
    Ok(())
}

async fn push(
    catalogue: &Catalogue,
    remote: &impl Remote,
    cancel: &CancellationToken,
) -> Result<()> {
    let ack = catalogue.run(|cat| prepare_ack(&cat)).await?;
    loop {
        if cancel.is_cancelled() {
            return Ok(());
        }
        let next = catalogue.run(|cat| {
            let db = cat.connect()?;
            db.query_row(
                "SELECT o.seq,o.body,o.drive_id,s.device FROM sync_outbox o CROSS JOIN sync_state s
                 WHERE o.uploaded=0 AND s.row=1 ORDER BY o.seq LIMIT 1", [], |r| {
                    let seq = r.get(0)?;
                    let device: String = r.get(3)?;
                    Ok(Pending{upload: Upload::Batch(seq),name:store::batch_name(&device,seq),body:r.get(1)?,id:r.get(2)?})
                },
            ).optional().map_err(err)
        }).await?;
        let Some(next) = next else { break };
        upload(catalogue, remote, next).await?;
    }
    if let Some(ack) = ack.filter(|_| !cancel.is_cancelled()) {
        upload(catalogue, remote, ack).await?;
    }
    Ok(())
}

pub(super) async fn mark_synced(catalogue: &Catalogue) -> Result<()> {
    catalogue
        .run(|cat| {
            let db = cat.connect()?;
            db.execute(
                "UPDATE sync_state SET last_sync=?1 WHERE row=1",
                [crate::persistence::now()],
            )
            .map_err(err)?;
            Ok(())
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue_sync::drive::{Change, Changes, Files};
    use std::{
        collections::BTreeMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
    };

    #[derive(Default)]
    struct TestDrive {
        state: Mutex<Cloud>,
        lose_response: AtomicBool,
        listing_page_size: Option<usize>,
        active_reads: AtomicUsize,
        peak_reads: AtomicUsize,
    }

    #[derive(Default)]
    struct Cloud {
        files: BTreeMap<String, (File, String)>,
        changes: Vec<Change>,
        reservations: usize,
    }

    impl TestDrive {
        fn files_named(&self, part: &str) -> Vec<String> {
            self.state
                .lock()
                .unwrap()
                .files
                .iter()
                .filter(|(_, (file, _))| file.name.contains(part))
                .map(|(id, _)| id.clone())
                .collect()
        }

        fn remove(&self, id: &str) {
            let mut state = self.state.lock().unwrap();
            state.files.remove(id).unwrap();
            state.changes.push(Change {
                file_id: Some(id.into()),
                removed: true,
                file: None,
            });
        }
    }

    impl Remote for TestDrive {
        async fn start(&self) -> Result<String> {
            Ok(self.state.lock().unwrap().changes.len().to_string())
        }

        async fn list(&self, next: Option<&str>) -> Result<Files> {
            let state = self.state.lock().unwrap();
            let offset = next
                .map(|value| value.parse::<usize>().unwrap())
                .unwrap_or_default();
            let files = state
                .files
                .values()
                .rev()
                .skip(offset)
                .take(self.listing_page_size.unwrap_or(1))
                .map(|(file, _)| file.clone())
                .collect::<Vec<_>>();
            Ok(Files {
                next_page_token: (offset + files.len() < state.files.len())
                    .then(|| (offset + files.len()).to_string()),
                files,
            })
        }

        async fn event_files(&self, next: Option<&str>) -> Result<Files> {
            self.list(next).await
        }

        async fn delete_event_file(&self, id: &str) -> Result<()> {
            self.remove(id);
            Ok(())
        }

        async fn changes(&self, cursor: &str) -> Result<Changes> {
            let state = self.state.lock().unwrap();
            let offset = cursor.parse::<usize>().unwrap();
            let end = (offset + 1).min(state.changes.len());
            let has_next = end < state.changes.len();
            Ok(Changes {
                changes: state.changes[offset..end].to_vec(),
                next_page_token: has_next.then(|| end.to_string()),
                new_start_page_token: (!has_next).then(|| end.to_string()),
            })
        }

        async fn read(&self, id: &str) -> Result<String> {
            let active = self.active_reads.fetch_add(1, Ordering::Relaxed) + 1;
            self.peak_reads.fetch_max(active, Ordering::Relaxed);
            tokio::task::yield_now().await;
            self.active_reads.fetch_sub(1, Ordering::Relaxed);
            self.state
                .lock()
                .unwrap()
                .files
                .get(id)
                .map(|(_, body)| body.clone())
                .ok_or_else(|| HISTORY_LOST.into())
        }

        async fn reserve(&self) -> Result<String> {
            let mut state = self.state.lock().unwrap();
            state.reservations += 1;
            Ok(format!("file-{:04}", state.reservations))
        }

        async fn create(&self, id: &str, name: &str, content: &str) -> Result<()> {
            let mut state = self.state.lock().unwrap();
            if let Some((file, body)) = state.files.get(id) {
                return if file.name == name && body == content {
                    Ok(())
                } else {
                    Err(HISTORY_LOST.into())
                };
            }
            let file = File {
                id: id.into(),
                name: name.into(),
                trashed: false,
            };
            state
                .files
                .insert(id.into(), (file.clone(), content.into()));
            state.changes.push(Change {
                file_id: Some(id.into()),
                removed: false,
                file: Some(file),
            });
            if self.lose_response.swap(false, Ordering::SeqCst) {
                return Err("connection lost after upload".into());
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn two_devices_exchange_events_once_and_expire_cloud_history() {
        let drive = TestDrive::default();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = Catalogue::new(a.path()).unwrap();
        let second = Catalogue::new(b.path()).unwrap();
        let at = crate::persistence::now();
        for (cat, device) in [(&first, "A"), (&second, "B")] {
            store::enroll(cat, "account").unwrap();
            crate::event_log::EventLog::new(cat.root()).unwrap();
            let db = rusqlite::Connection::open(cat.root().join("data/events.db")).unwrap();
            db.execute(
                "INSERT INTO actions VALUES(?1,'Play','user',?2,1,1)",
                params![device, at],
            )
            .unwrap();
            let payload = serde_json::json!({"youtubeId":"abcdefghijk","queueEntryId":device,"queueId":device,"playbackSessionId":device,"startPositionMs":0,"durationMs":1000,"trigger":"direct_play"});
            db.execute("INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload) VALUES(?1,?1,'playback_start','user',?2,?3)",params![device,at,payload.to_string()]).unwrap();
        }
        let cancel = CancellationToken::new();
        super::super::events::exchange(&first, &drive, &cancel)
            .await
            .unwrap();
        let history = rusqlite::Connection::open(first.root().join("data/events.db")).unwrap();
        history
            .execute_batch("DELETE FROM event_receipts; DELETE FROM event_uploads;")
            .unwrap();
        drop(history);
        for cat in [&first, &second, &first, &second] {
            exchange(cat, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
        }
        assert_eq!(drive.files_named("resonance-events").len(), 2);
        for cat in [&first, &second] {
            let db = rusqlite::Connection::open(cat.root().join("data/events.db")).unwrap();
            for sql in [
                "SELECT count(*) FROM event_sources",
                "SELECT count(*) FROM event_receipts",
                "SELECT count(*) FROM events",
                "SELECT play_starts FROM combined_lifetime",
            ] {
                let expected = if sql.contains("event_sources") { 1 } else { 2 };
                assert_eq!(
                    db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(),
                    expected
                );
            }
            assert_eq!(
                db.query_row("SELECT count(*) FROM active_playback", [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
            db.execute(
                "UPDATE aggregation_state SET raw_pruned_before=?1",
                [at + 1],
            )
            .unwrap();
        }
        exchange(&first, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert!(drive.files_named("resonance-events").is_empty());
        let c = tempfile::tempdir().unwrap();
        let third = Catalogue::new(c.path()).unwrap();
        store::enroll(&third, "account").unwrap();
        for _ in 0..2 {
            exchange(&third, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
        }
        let db = rusqlite::Connection::open(third.root().join("data/events.db")).unwrap();
        for table in ["combined_daily", "combined_lifetime"] {
            assert_eq!(
                db.query_row(&format!("SELECT play_starts FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                2
            );
        }
        assert_eq!(
            db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(drive.files_named("resonance-stats-v2-").len(), 2);
        assert_eq!(drive.files_named("resonance-stat-part-").len(), 4);
        drive.remove(&drive.files_named("resonance-stat-part-")[0]);
        for cat in [&first, &second] {
            exchange(cat, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
        }
        assert_eq!(drive.files_named("resonance-stat-part-").len(), 4);
        assert_eq!(drive.files_named("resonance-stats-v2-").len(), 2);
    }

    #[tokio::test]
    async fn preview_reads_drive_history_concurrently_with_a_fixed_limit() {
        let drive = TestDrive {
            listing_page_size: Some(10),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        store::enroll(&catalogue, "same-account").unwrap();
        for index in 0..6 {
            catalogue
                .playlist_mutate(
                    &format!("playlist-{index}"),
                    "create",
                    Some(format!("Playlist {index}")),
                    None,
                )
                .unwrap();
            exchange(&catalogue, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
        }
        assert!(drive.state.lock().unwrap().files.len() > 10);
        assert_eq!(drive.peak_reads.swap(0, Ordering::Relaxed), 1);

        let counts = preview(&drive, |_| {}).await.unwrap();

        assert_eq!(counts.playlists, 6);
        assert_eq!(
            drive.peak_reads.load(Ordering::Relaxed),
            INITIAL_READ_CONCURRENCY
        );
    }

    #[tokio::test]
    async fn reconnect_to_empty_project_requires_explicit_rebuild_and_restores_catalogue() {
        let dir = tempfile::tempdir().unwrap();
        let device = Catalogue::new(dir.path()).unwrap();
        store::tests::track(&device);
        store::enroll(&device, "same-account").unwrap();
        let pilot = TestDrive::default();
        exchange(&device, &pilot, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert!(counts(&device).unwrap().has_batches);
        let production = TestDrive::default();
        let other_dir = tempfile::tempdir().unwrap();
        let other = Catalogue::new(other_dir.path()).unwrap();
        store::enroll(&other, "same-account").unwrap();
        exchange(&other, &production, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert_eq!(production.files_named("ack-").len(), 1);
        assert!(!preview(&production, |_| {}).await.unwrap().has_batches);
        assert_eq!(
            verify_anchor(&device, &production).await.unwrap_err(),
            HISTORY_LOST
        );
        store::enroll(&device, "same-account").unwrap();
        assert_eq!(
            exchange(&device, &production, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            HISTORY_LOST
        );
        assert!(production.files_named("batch-").is_empty());
        device
            .connect()
            .unwrap()
            .execute("UPDATE tracks SET favorite=1", [])
            .unwrap();
        assert!(store::connect(&device, "wrong-account", true).is_err());
        store::connect(&device, "same-account", true).unwrap();
        exchange(&device, &production, CancellationToken::new(), || {})
            .await
            .unwrap();
        verify_anchor(&device, &production).await.unwrap();
        let cloud = preview(&production, |_| {}).await.unwrap();
        assert!(cloud.has_batches);
        assert_eq!((cloud.tracks, cloud.favorites), (1, 1));
        exchange(&other, &production, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert_eq!(counts(&other).unwrap().favorites, 1);
    }

    #[tokio::test]
    async fn removed_offline_device_must_confirm_reconnection_before_uploading() {
        let drive = TestDrive::default();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        store::tests::track(&a);
        for device in [&a, &b, &a] {
            store::enroll(device, "same-account").unwrap();
            exchange(device, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
        }
        let id = store::state_on(&b.connect().unwrap()).unwrap().device;
        remove_device(&a, &drive, &id).await.unwrap();
        assert!(
            store::state_on(&a.connect().unwrap())
                .unwrap()
                .peers
                .is_empty()
        );
        let cloud = preview(&drive, |_| {}).await.unwrap();
        assert_eq!(cloud.removals[&id].len(), 1);
        let before = drive.files_named("batch-");
        b.connect()
            .unwrap()
            .execute("UPDATE tracks SET favorite=1", [])
            .unwrap();
        assert_eq!(
            exchange(&b, &drive, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            store::REVOKED
        );
        assert_eq!(drive.files_named("batch-"), before);
        assert!(store::state_on(&b.connect().unwrap()).unwrap().pending > 0);

        confirm_reconnection(&drive, &cloud.removals[&id])
            .await
            .unwrap();
        store::connect(&b, "same-account", false).unwrap();
        for device in [&b, &a, &b] {
            exchange(device, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
        }
        let state = store::state_on(&a.connect().unwrap()).unwrap();
        assert_eq!(state.peers[0].device, id);
        assert_eq!(counts(&a).unwrap().favorites, 1);
        assert!(
            !preview(&drive, |_| {})
                .await
                .unwrap()
                .removals
                .contains_key(&id)
        );

        remove_device(&a, &drive, &id).await.unwrap();
        assert_eq!(
            exchange(&b, &drive, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            store::REVOKED
        );
        let second = preview(&drive, |_| {}).await.unwrap();
        assert_eq!(second.removals[&id].len(), 1);
        assert_ne!(second.removals[&id], cloud.removals[&id]);
    }

    #[tokio::test]
    async fn preview_retry_after_restart_and_verify_two_device_revisions() {
        let drive = TestDrive::default();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        store::tests::track(&a);
        store::enroll(&a, "same-account").unwrap();
        drive.lose_response.store(true, Ordering::SeqCst);
        assert_eq!(
            exchange(&a, &drive, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            "connection lost after upload"
        );
        let reserved = drive.files_named("batch-");
        assert_eq!(reserved.len(), 1);
        assert_eq!(store::state_on(&a.connect().unwrap()).unwrap().pending, 1);
        drop(a);
        let a = Catalogue::new(left.path()).unwrap();
        exchange(&a, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert_eq!(drive.files_named("batch-"), reserved);
        let mut progress = Vec::new();
        let cloud = preview(&drive, |event| progress.push(event)).await.unwrap();
        assert!(matches!(
            progress.as_slice(),
            [
                PreviewProgress::Reading { files: 0 },
                PreviewProgress::Reading { files: 1 },
                ..,
                PreviewProgress::Applying
            ]
        ));
        assert_eq!(
            (cloud.tracks, cloud.favorites, cloud.playlists, cloud.edits),
            (1, 0, 0, 0)
        );
        assert_eq!(counts(&b).unwrap().tracks, 0);
        store::enroll(&b, "same-account").unwrap();
        let changed = Arc::new(AtomicBool::new(false));
        let changed_in_worker = changed.clone();
        exchange(&b, &drive, CancellationToken::new(), move || {
            changed_in_worker.store(true, Ordering::SeqCst)
        })
        .await
        .unwrap();
        assert!(changed.load(Ordering::SeqCst));
        assert_eq!(counts(&b).unwrap().tracks, 1);
        exchange(&a, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        for device in [&a, &b] {
            let revision = store::state_on(&device.connect().unwrap()).unwrap();
            assert_eq!(revision.pending, 0);
            assert_eq!(revision.peers.len(), 1);
            assert_eq!(revision.peers[0].matches, Some(true));
        }
        assert_eq!(drive.files_named("batch-"), reserved);
        a.playlist_mutate("pending", "create", Some("Pending".into()), None)
            .unwrap();
        let revision = store::status(&a).unwrap();
        assert_eq!(revision.pending, 1);
        assert_eq!(revision.peers[0].matches, None);
        drive.remove(&reserved[0]);
        assert_eq!(
            exchange(&a, &drive, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            HISTORY_LOST
        );
        assert_eq!(counts(&a).unwrap().tracks, 1);
    }

    #[tokio::test]
    async fn checksum_disagreement_blocks_local_upload_and_preview() {
        let drive = TestDrive::default();
        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        store::tests::track(&catalogue);
        store::enroll(&catalogue, "same-account").unwrap();
        exchange(&catalogue, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();

        let original = drive.files_named("ack-").pop().unwrap();
        let mut ack: store::Ack =
            serde_json::from_str(&drive.read(&original).await.unwrap()).unwrap();
        ack.device = "1".repeat(32);
        let different_digit = if ack.digest.starts_with('0') {
            "1"
        } else {
            "0"
        };
        ack.digest.replace_range(..1, different_digit);
        let id = drive.reserve().await.unwrap();
        drive
            .create(
                &id,
                &store::ack_name(&ack.device, ack.revision),
                &serde_json::to_string(&ack).unwrap(),
            )
            .await
            .unwrap();
        let before = drive.state.lock().unwrap().files.len();

        catalogue
            .playlist_mutate("pending", "create", Some("Pending".into()), None)
            .unwrap();
        assert_eq!(
            exchange(&catalogue, &drive, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            super::super::CHECKSUM_MISMATCH,
        );
        assert_eq!(drive.state.lock().unwrap().files.len(), before);
        assert_eq!(store::status(&catalogue).unwrap().pending, 1);

        let preview_error = match preview(&drive, |_| {}).await {
            Ok(_) => panic!("preview accepted inconsistent history"),
            Err(error) => error,
        };
        assert_eq!(preview_error, super::super::CHECKSUM_MISMATCH);
    }

    #[tokio::test]
    async fn restored_snapshot_cannot_publish_over_its_newer_drive_history() {
        for publish_batch in [false, true] {
            let drive = TestDrive::default();
            let original = tempfile::tempdir().unwrap();
            let restored = tempfile::tempdir().unwrap();
            let catalogue = Catalogue::new(original.path()).unwrap();
            store::tests::track(&catalogue);
            store::enroll(&catalogue, "same-account").unwrap();
            exchange(&catalogue, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();

            let data = restored.path().join("data");
            std::fs::create_dir(&data).unwrap();
            catalogue
                .connect()
                .unwrap()
                .execute("VACUUM INTO ?1", [data.join("local.db").to_str().unwrap()])
                .unwrap();

            if publish_batch {
                catalogue
                    .playlist_mutate("newer", "create", Some("Newer".into()), None)
                    .unwrap();
            } else {
                let peer = tempfile::tempdir().unwrap();
                let peer = Catalogue::new(peer.path()).unwrap();
                store::enroll(&peer, "same-account").unwrap();
                peer.playlist_mutate("newer", "create", Some("Newer".into()), None)
                    .unwrap();
                exchange(&peer, &drive, CancellationToken::new(), || {})
                    .await
                    .unwrap();
                drive.lose_response.store(true, Ordering::SeqCst);
                assert_eq!(
                    exchange(&catalogue, &drive, CancellationToken::new(), || {})
                        .await
                        .unwrap_err(),
                    "connection lost after upload",
                );
            }
            exchange(&catalogue, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
            let before = drive.state.lock().unwrap().files.len();
            drop(catalogue);

            let restored = Catalogue::new(restored.path()).unwrap();
            restored
                .playlist_mutate("pending", "create", Some("Pending".into()), None)
                .unwrap();
            assert_eq!(
                exchange(&restored, &drive, CancellationToken::new(), || {})
                    .await
                    .unwrap_err(),
                HISTORY_LOST
            );
            assert_eq!(drive.state.lock().unwrap().files.len(), before);
            assert_eq!(store::status(&restored).unwrap().pending, 1);
        }
    }

    #[tokio::test]
    async fn concurrent_playlist_and_favorite_changes_merge_through_catalogue_operations() {
        let drive = TestDrive::default();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        let track = |id: &str| {
            serde_json::from_value::<crate::models::Track>(serde_json::json!({
                "id": format!("youtube:{id}"), "youtubeId": id, "source": "youtube",
                "title": format!("Track {id}"), "duration": 42,
            }))
            .unwrap()
        };
        let songs = vec![track("abcdefghij2"), track("abcdefghij1")];
        let playlist = "shared-playlist";
        let ids = |catalogue: &Catalogue| {
            catalogue
                .query(crate::catalogue::Query {
                    playlist_id: Some(playlist.into()),
                    ..Default::default()
                })
                .unwrap()
                .tracks
                .into_iter()
                .map(|track| track.youtube_id.unwrap())
                .collect::<Vec<_>>()
        };
        for device in [&a, &b] {
            store::enroll(device, "same-account").unwrap();
        }
        a.playlist_mutate(playlist, "create", Some("Original name".into()), None)
            .unwrap();
        a.track_batch(songs.clone(), "playlist-add", Some(playlist))
            .unwrap();
        exchange(&a, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        exchange(&b, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert_eq!(ids(&b), ["abcdefghij2", "abcdefghij1"]);

        a.playlist_mutate(playlist, "rename", Some("New name".into()), None)
            .unwrap();
        b.playlist_mutate(playlist, "pin", None, None).unwrap();
        b.remember(songs[0].clone(), "favorite").unwrap();
        for device in [&a, &b, &a] {
            exchange(device, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
        }
        for device in [&a, &b] {
            let summary = serde_json::to_value(device.playlist_catalogue().unwrap()).unwrap();
            assert_eq!(summary[0]["name"], "New name");
            assert_eq!(summary[0]["pinned"], true);
            assert_eq!(ids(device), ["abcdefghij2", "abcdefghij1"]);
            assert_eq!(counts(device).unwrap().favorites, 1);
        }

        a.track_batch(vec![songs[0].clone()], "remove", None)
            .unwrap();
        for device in [&a, &b] {
            exchange(device, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
            assert_eq!(ids(device), ["abcdefghij1"]);
            assert_eq!(counts(device).unwrap().favorites, 0);
        }
    }

    #[tokio::test]
    async fn a_new_device_detects_a_missing_final_batch_confirmed_by_a_peer() {
        let drive = TestDrive::default();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        store::tests::track(&a);
        store::enroll(&a, "same-account").unwrap();
        exchange(&a, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        drive.remove(&drive.files_named("batch-")[0]);

        assert_eq!(preview(&drive, |_| {}).await.err().unwrap(), HISTORY_LOST);
        store::enroll(&b, "same-account").unwrap();
        b.playlist_mutate("offline", "create", Some("Offline".into()), None)
            .unwrap();
        assert_eq!(
            exchange(&b, &drive, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            HISTORY_LOST
        );
        drop(b);
        let b = Catalogue::new(right.path()).unwrap();
        let state = store::state_on(&b.connect().unwrap()).unwrap();
        assert!(state.cursor.is_none());
        assert_eq!(
            exchange(&b, &drive, CancellationToken::new(), || {})
                .await
                .unwrap_err(),
            HISTORY_LOST
        );
        assert_eq!(state.waiting, 0);
        assert_eq!(state.pending, 1);
        assert_eq!(counts(&b).unwrap().playlists, 1);
        assert!(drive.files_named("batch-").is_empty());
    }

    #[tokio::test]
    async fn an_incremental_gap_requires_a_full_scan_before_uploading() {
        for batch_available in [true, false] {
            let drive = TestDrive::default();
            let left = tempfile::tempdir().unwrap();
            let right = tempfile::tempdir().unwrap();
            let a = Catalogue::new(left.path()).unwrap();
            let b = Catalogue::new(right.path()).unwrap();
            for device in [&a, &b] {
                store::enroll(device, "same-account").unwrap();
            }
            exchange(&b, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
            assert!(store::status(&b).unwrap().cursor.is_some());

            store::tests::track(&a);
            exchange(&a, &drive, CancellationToken::new(), || {})
                .await
                .unwrap();
            let batch = drive.files_named("batch-").pop().unwrap();
            {
                // The incremental feed delivers the acknowledgement without its batch.
                let mut cloud = drive.state.lock().unwrap();
                cloud
                    .changes
                    .retain(|change| change.file_id.as_deref() != Some(&batch));
                if !batch_available {
                    cloud.files.remove(&batch);
                }
            }
            b.playlist_mutate("pending", "create", Some("Pending".into()), None)
                .unwrap();
            let result = exchange(&b, &drive, CancellationToken::new(), || {}).await;
            let state = store::status(&b).unwrap();
            if batch_available {
                result.unwrap();
                assert_eq!(counts(&b).unwrap().tracks, 1);
                assert_eq!(state.pending, 0);
                assert!(state.cursor.is_some());
                assert_eq!(drive.files_named("batch-").len(), 2);
            } else {
                assert_eq!(result.unwrap_err(), HISTORY_LOST);
                assert_eq!(counts(&b).unwrap().playlists, 1);
                assert_eq!(state.pending, 1);
                assert!(state.cursor.is_none());
                assert!(drive.files_named("batch-").is_empty());
            }
        }
    }

    #[tokio::test]
    async fn first_pull_retries_backup_before_applying_staged_changes() {
        let drive = TestDrive::default();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        store::tests::track(&a);
        store::enroll(&a, "same-account").unwrap();
        store::enroll(&b, "same-account").unwrap();
        exchange(&a, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();

        let unavailable = right.path().join("data/backups/publisher.lock");
        std::fs::create_dir_all(&unavailable).unwrap();
        assert!(
            exchange(&b, &drive, CancellationToken::new(), || {})
                .await
                .is_err()
        );
        let state = store::state_on(&b.connect().unwrap()).unwrap();
        assert!(state.cursor.is_none());
        assert_eq!(state.waiting, 1);
        assert_eq!(counts(&b).unwrap().tracks, 0);

        drop(b);
        std::fs::remove_dir(&unavailable).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        exchange(&b, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert_eq!(counts(&b).unwrap().tracks, 1);
        let backup = b.local_backups().unwrap().pop().unwrap();
        assert_eq!(backup.kind, "before-sync");
        let contents: serde_json::Value =
            serde_json::from_slice(&std::fs::read(backup.path).unwrap()).unwrap();
        assert_eq!(contents["tracks"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn storage_failure_during_apply_preserves_staged_work_for_next_run() {
        let drive = TestDrive::default();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        store::tests::track(&a);
        store::enroll(&a, "same-account").unwrap();
        store::enroll(&b, "same-account").unwrap();
        exchange(&a, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        a.connect()
            .unwrap()
            .execute(
                "UPDATE tracks SET favorite=1 WHERE youtube_id='abcdefghijk'",
                [],
            )
            .unwrap();
        exchange(&a, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        let db = b.connect().unwrap();
        db.execute_batch(
            "CREATE TRIGGER test_storage_failure BEFORE INSERT ON sync_progress
             WHEN NEW.seq=2 BEGIN SELECT RAISE(ABORT,'database or disk is full'); END;",
        )
        .unwrap();
        let changed = Arc::new(AtomicBool::new(false));
        let changed_in_worker = changed.clone();
        let result = exchange(&b, &drive, CancellationToken::new(), move || {
            changed_in_worker.store(true, Ordering::SeqCst)
        })
        .await;
        assert!(result.unwrap_err().contains("disk is full"));
        assert!(changed.load(Ordering::SeqCst));
        assert_eq!(counts(&b).unwrap().tracks, 1);
        assert_eq!(counts(&b).unwrap().favorites, 0);
        let pending = store::state_on(&db).unwrap();
        assert_eq!(pending.waiting, 1);
        assert_eq!(
            pending.progress.values().copied().collect::<Vec<_>>(),
            vec![1]
        );
        assert!(pending.cursor.is_none());
        db.execute_batch("DROP TRIGGER test_storage_failure")
            .unwrap();
        exchange(&b, &drive, CancellationToken::new(), || {})
            .await
            .unwrap();
        assert_eq!(counts(&b).unwrap().tracks, 1);
        assert_eq!(counts(&b).unwrap().favorites, 1);
        let state = store::state_on(&db).unwrap();
        assert_eq!(state.waiting, 0);
        assert!(state.cursor.is_some());
    }
}
