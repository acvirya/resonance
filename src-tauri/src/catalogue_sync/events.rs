use super::{Result, drive::Remote, store, worker};
use crate::{
    catalogue::Catalogue,
    event_log::{EventLog, stats_sync, transfer},
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

// Raw history expires independently of the immutable catalogue revision chain.
pub(super) async fn exchange(
    catalogue: &Catalogue,
    remote: &impl Remote,
    cancel: &CancellationToken,
) -> Result<()> {
    let (log, account, cutoff, mut through, ceiling) = catalogue
        .run(|cat| {
            let account = store::state_on(&cat.connect()?)?
                .account
                .ok_or("Disconnected")?;
            let log = Arc::new(EventLog::new(cat.root())?);
            let (cutoff, through, ceiling) = log.prepare_transfer(&account)?;
            Ok((log, account, cutoff, through, ceiling))
        })
        .await?;
    let mut files = Vec::new();
    let mut next = None;
    let mut cursors = std::collections::HashSet::new();
    loop {
        if cancel.is_cancelled() {
            return Ok(());
        }
        let page = remote.event_files(next.as_deref()).await?;
        files.extend(page.files.into_iter().filter(|f| !f.trashed));
        match page.next_page_token {
            Some(token) if cursors.insert(token.clone()) => next = Some(token),
            Some(_) => return Err("Google Drive repeated a listing cursor.".into()),
            None => break,
        }
    }
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    exchange_stats(catalogue, remote, cancel, &log, &account, &files).await?;
    let mut received = catalogue
        .run({
            let log = log.clone();
            let account = account.clone();
            move |_| log.received_events(&account)
        })
        .await?;
    let mut present = std::collections::HashSet::new();
    for file in files {
        if cancel.is_cancelled() {
            return Ok(());
        }
        match transfer::expired(&file.name, cutoff) {
            None => continue,
            Some(true) => remote.delete_event_file(&file.id).await?,
            Some(false)
                if present.insert(file.name.clone()) && received.insert(file.name.clone()) =>
            {
                let body = remote.read(&file.id).await?;
                let log = log.clone();
                let account = account.clone();
                catalogue
                    .run(move |_| log.import_events(&account, &file.name, &body, cutoff))
                    .await?;
            }
            _ => {}
        }
    }
    catalogue
        .run({
            let log = log.clone();
            move |_| log.project_imports()
        })
        .await?;
    while !cancel.is_cancelled() {
        let batch = catalogue
            .run({
                let log = log.clone();
                move |_| log.pending_events(through, cutoff, ceiling)
            })
            .await?;
        let Some(batch) = batch else {
            return worker::mark_synced(catalogue).await;
        };
        // A lost create response leaves an immutable batch on Drive. The import above
        // verifies its digest before we advance the local upload cursor.
        if !present.contains(&batch.name) {
            let id = remote.reserve().await?;
            remote.create(&id, &batch.name, &batch.body).await?;
        }
        through = batch.through;
        let log = log.clone();
        let account = account.clone();
        catalogue
            .run(move |_| log.mark_uploaded(&account, &batch))
            .await?;
    }
    Ok(())
}

async fn exchange_stats(
    catalogue: &Catalogue,
    remote: &impl Remote,
    cancel: &CancellationToken,
    log: &Arc<EventLog>,
    account: &str,
    files: &[super::drive::File],
) -> Result<()> {
    let state = catalogue
        .run({
            let log = log.clone();
            let account = account.to_owned();
            move |_| log.stats_state(&account)
        })
        .await?;

    let mut latest = std::collections::BTreeMap::new();
    let mut parts = std::collections::HashMap::new();
    for file in files
        .iter()
        .filter(|file| file.name.starts_with(stats_sync::PART_PREFIX))
    {
        parts.insert(file.name.as_str(), file.id.as_str());
    }
    for file in files {
        let Some((device, revision)) = stats_sync::parse(&file.name) else {
            continue;
        };
        if let Some((old, previous)) = latest.get(&device).copied() {
            let previous: &super::drive::File = previous;
            if old == revision && previous.name != file.name {
                return Err("Conflicting listening statistics snapshots".into());
            }
            if old >= revision {
                continue;
            }
        }
        latest.insert(device, (revision, file));
    }
    let published = latest.get(&state.device).map_or(0, |(rev, _)| *rev);
    if published > state.revision {
        return Err("This device has an older copy of its listening statistics".into());
    }
    if cancel.is_cancelled() {
        return Ok(());
    }
    if state.revision > 0 {
        let mut revision = published;
        let mut keep = std::collections::HashSet::new();
        let current = latest.get(&state.device).map(|(_, file)| *file);
        if published == state.revision {
            let file = current.ok_or("Missing statistics manifest")?;
            if file.name.starts_with(stats_sync::V2) {
                let body = remote.read(&file.id).await?;
                keep.extend(stats_sync::Manifest::read(&file.name, &body)?.parts);
            }
        }
        if published < state.revision || keep.iter().any(|name| !parts.contains_key(name.as_str()))
        {
            let log = log.clone();
            let publication = catalogue.run(move |_| log.stats_publication()).await?;
            let (_, local_revision) =
                stats_sync::parse(&publication.name).ok_or("Invalid local revision")?;
            if local_revision == published
                && current.is_some_and(|file| file.name != publication.name)
            {
                return Err("Conflicting listening statistics snapshots".into());
            }
            revision = local_revision;
            keep.clear();
            for (name, body) in &publication.parts {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                keep.insert(name.clone());
                if let Some(id) = parts.get(name.as_str()) {
                    if remote.read(id).await? == *body {
                        continue;
                    }
                    remote.delete_event_file(id).await?;
                }
                let id = remote.reserve().await?;
                remote.create(&id, name, body).await?;
            }
            if cancel.is_cancelled() {
                return Ok(());
            }
            if revision > published {
                let id = remote.reserve().await?;
                remote
                    .create(&id, &publication.name, &publication.body)
                    .await?;
            }
        }
        let prefix = format!("{}{}-", stats_sync::PART_PREFIX, state.device.simple());
        for file in files {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let obsolete = stats_sync::parse(&file.name)
                .is_some_and(|(device, old)| device == state.device && old < revision);
            if obsolete || (file.name.starts_with(&prefix) && !keep.contains(&file.name)) {
                remote.delete_event_file(&file.id).await?;
            }
        }
    }
    for (device, (_, file)) in latest {
        if cancel.is_cancelled() {
            return Ok(());
        }
        if device == state.device || state.peers.get(&device) == Some(&file.name) {
            continue;
        }
        let body = remote.read(&file.id).await?;

        let name = file.name.clone();
        if !name.starts_with(stats_sync::V2) {
            let log = log.clone();
            let account = account.to_owned();
            catalogue
                .run(move |_| log.stats_import(&account, &name, &body))
                .await?;
            continue;
        }
        let manifest = Arc::new(stats_sync::Manifest::read(&name, &body)?);
        let missing = catalogue
            .run({
                let log = log.clone();
                let manifest = manifest.clone();
                move |_| log.missing_parts(&manifest)
            })
            .await?;
        for part in missing {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let id = parts
                .get(part.as_str())
                .ok_or("A statistics part is missing from Drive")?;
            let body = remote.read(id).await?;
            let log = log.clone();
            let account = account.to_owned();
            catalogue
                .run(move |_| log.stage_part(&account, device, &part, &body))
                .await?;
        }
        if cancel.is_cancelled() {
            return Ok(());
        }
        let log = log.clone();
        let account = account.to_owned();
        catalogue
            .run(move |_| log.commit_parts(&account, &name, &manifest))
            .await?;
    }
    Ok(())
}
