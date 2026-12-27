use super::{Result, drive::Remote, store, worker};
use crate::{
    catalogue::Catalogue,
    event_log::{EventLog, transfer},
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

// Raw history expires independently of the immutable catalogue revision chain.
pub(super) async fn exchange(
    catalogue: &Catalogue,
    remote: &impl Remote,
    cancel: &CancellationToken,
) -> Result<()> {
    let (log, account, cutoff, mut through) = catalogue
        .run(|cat| {
            let account = store::state_on(&cat.connect()?)?
                .account
                .ok_or("Disconnected")?;
            let log = Arc::new(EventLog::new(cat.root())?);
            let (cutoff, through) = log.prepare_transfer(&account)?;
            Ok((log, account, cutoff, through))
        })
        .await?;
    let mut files = Vec::new();
    let mut next = None;
    loop {
        if cancel.is_cancelled() {
            return Ok(());
        }
        let page = remote.event_files(next.as_deref()).await?;
        files.extend(page.files.into_iter().filter(|f| !f.trashed));
        next = page.next_page_token;
        if next.is_none() {
            break;
        }
    }
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let mut received = catalogue
        .run({
            let log = log.clone();
            let account = account.clone();
            move |_| log.received_events(&account)
        })
        .await?;
    for file in files {
        if cancel.is_cancelled() {
            return Ok(());
        }
        match transfer::expired(&file.name, cutoff) {
            None => continue,
            Some(true) => remote.delete_event_file(&file.id).await?,
            Some(false) if received.insert(file.name.clone()) => {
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
                move |_| log.pending_events(through, cutoff)
            })
            .await?;
        let Some(batch) = batch else {
            return worker::mark_synced(catalogue).await;
        };
        let id = remote.reserve().await?;
        remote.create(&id, &batch.name, &batch.body).await?;
        through = batch.through;
        let log = log.clone();
        let account = account.clone();
        catalogue
            .run(move |_| log.mark_uploaded(&account, through))
            .await?;
    }
    Ok(())
}
