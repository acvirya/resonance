mod auth;
mod drive;
mod events;
mod protocol;
mod store;
mod worker;

#[cfg(target_os = "android")]
pub(crate) use auth::android_plugin;
pub(crate) use protocol::validate_track_metadata;
pub(crate) use store::install;

use crate::catalogue::Catalogue;
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State, ipc::Channel};
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, String>;

const HISTORY_LOST: &str = "Google Drive sync history is missing or changed. The local catalogue and pending edits are safe.";
const CHECKSUM_MISMATCH: &str =
    "Catalogue checksum differs from another device at the same revision.";
const WRONG_ACCOUNT: &str =
    "This catalogue is linked to a different Google account. Reconnect that account.";

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

struct PreviewSession {
    removals: Vec<String>,
    rebuild: bool,
    account: String,
    auth: auth::Session,
    expires: Instant,
}

struct CachedToken {
    verified: bool,
    access: Zeroizing<String>,
    expires: Instant,
}

pub(crate) struct Sync {
    client: Client,
    gate: AsyncMutex<()>,
    preview: AsyncMutex<Option<PreviewSession>>,
    access: AsyncMutex<Option<CachedToken>>,
    error: Mutex<Option<String>>,
    cancel: Mutex<Option<CancellationToken>>,
}

impl Sync {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: drive::client()?,
            gate: AsyncMutex::new(()),
            preview: AsyncMutex::new(None),
            access: AsyncMutex::new(None),
            error: Mutex::new(None),
            cancel: Mutex::new(None),
        })
    }

    fn set_error(&self, error: Option<String>) {
        if let Ok(mut slot) = self.error.lock() {
            *slot = error;
        }
    }

    async fn active_drive(
        &self,
        app: &AppHandle,
        catalogue: &Catalogue,
        account: &str,
    ) -> Result<drive::Drive> {
        let mut cache = self.access.lock().await;
        if let Some(token) = cache.as_ref().filter(|t| t.expires > Instant::now()) {
            let remote = drive::Drive::new(&app, self.client.clone(), token.access.clone());
            match remote.account().await {
                Ok(actual) if actual == account => return Ok(remote),
                Ok(_) => return Err(WRONG_ACCOUNT.into()),
                Err(error) if error == drive::REAUTHORIZE => {
                    cache.take();
                }
                Err(error) => return Err(error),
            }
        }
        let root = catalogue.root().to_owned();
        let grant = auth::authorize(app, &self.client, root.clone(), false).await?;
        let remote = drive::Drive::new(&app, self.client.clone(), grant.access.clone());
        if remote.account().await? != account {
            cache.take();
            return Err(WRONG_ACCOUNT.into());
        }
        let token = auth::persist(root, grant).await?;
        cache.replace(CachedToken {
            verified: false,
            access: token.clone(),
            expires: Instant::now() + Duration::from_secs(20 * 60),
        });
        Ok(remote)
    }

    async fn exchange(
        &self,
        app: &AppHandle,
        catalogue: &Catalogue,
        account: &str,
        cancel: CancellationToken,
    ) -> Result<()> {
        let remote = self.active_drive(app, catalogue, account).await?;
        let mut cache = self.access.lock().await;
        if let Some(token) = cache.as_mut().filter(|token| !token.verified) {
            worker::verify_anchor(catalogue, &remote).await?;
            token.verified = true;
        }
        drop(cache);
        let app = app.clone();
        worker::exchange(catalogue, &remote, cancel, move || {
            let _ = app.emit("catalogue-sync-updated", ());
        })
        .await
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    #[serde(flatten)]
    catalogue: store::State,
    available: bool,
    busy: bool,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    rebuild: bool,
    local: worker::Counts,
    remote: worker::Counts,
    reconnect: bool,
}

#[derive(Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub(crate) enum PreviewProgress {
    CheckingAccount,
    Reading { files: usize },
    Applying,
}

#[tauri::command]
pub(crate) async fn catalogue_sync_status(
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
) -> Result<Status> {
    status(&catalogue, &sync).await
}

async fn status(catalogue: &Catalogue, sync: &Sync) -> Result<Status> {
    let catalogue = catalogue.run(|cat| store::status(&cat)).await?;
    let busy = sync.gate.try_lock().is_err();
    let error = sync.error.lock().map_err(err)?.clone();
    Ok(Status {
        catalogue,
        available: cfg!(any(desktop, target_os = "android")),
        busy,
        error,
    })
}

#[tauri::command]
pub(crate) async fn catalogue_sync_preview(
    app: AppHandle,
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
    progress: Channel<PreviewProgress>,
) -> Result<Preview> {
    let _guard = sync
        .gate
        .try_lock()
        .map_err(|_| "Catalogue sync is busy. Try again shortly.")?;
    sync.preview.lock().await.take();
    let grant = auth::authorize(&app, &sync.client, catalogue.root().to_owned(), true).await?;
    let _ = progress.send(PreviewProgress::CheckingAccount);
    let remote = drive::Drive::new(&app, sync.client.clone(), grant.access.clone());
    let account = remote.account().await?;
    let state = catalogue
        .run(|cat| store::state_on(&cat.connect()?))
        .await?;
    if state
        .account
        .as_ref()
        .is_some_and(|current| current != &account)
    {
        return Err(WRONG_ACCOUNT.into());
    }
    let local = catalogue.run(|cat| worker::counts(&cat)).await?;
    let cloud = worker::preview(&remote, |event| {
        let _ = progress.send(event);
    })
    .await?;
    let removals = cloud
        .removals
        .get(&state.device)
        .cloned()
        .unwrap_or_default();
    let rebuild = local.has_batches && !cloud.has_batches;
    sync.preview.lock().await.replace(PreviewSession {
        removals,
        rebuild,
        account,
        auth: grant,
        expires: Instant::now() + Duration::from_secs(300),
    });
    Ok(Preview {
        rebuild,
        local,
        remote: cloud,
        reconnect: state.connected,
    })
}

#[tauri::command]
pub(crate) async fn catalogue_sync_confirm(
    app: AppHandle,
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
) -> Result<()> {
    let _guard = sync
        .gate
        .try_lock()
        .map_err(|_| "Catalogue sync is busy. Try again shortly.")?;
    let pending = sync
        .preview
        .lock()
        .await
        .take()
        .filter(|preview| preview.expires > Instant::now())
        .ok_or("The Google Drive preview expired. Connect again to review the merge.")?;
    let PreviewSession {
        removals,
        account,
        auth,
        rebuild,
        ..
    } = pending;
    if rebuild {
        let remote = drive::Drive::new(&app, sync.client.clone(), auth.access.clone());
        if remote.account().await? != account {
            return Err(WRONG_ACCOUNT.into());
        }
        if worker::preview(&remote, |_| {}).await?.has_batches {
            return Err("The Drive catalogue changed. Connect again to review it.".into());
        }
    }
    let backup = catalogue
        .run(move |cat| {
            if rebuild || store::state_on(&cat.connect()?)?.account.is_none() {
                cat.automatic_backup("before-sync", true)?;
            }
            Ok(())
        })
        .await;
    if let Err(error) = backup {
        sync.preview.lock().await.replace(PreviewSession {
            removals,
            rebuild,
            account,
            auth,
            expires: Instant::now() + Duration::from_secs(300),
        });
        return Err(error);
    }
    if !removals.is_empty() {
        let remote = drive::Drive::new(&app, sync.client.clone(), auth.access.clone());
        worker::confirm_reconnection(&remote, &removals).await?;
    }
    sync.access.lock().await.take();
    let access = auth::persist(catalogue.root().to_owned(), auth).await?;
    catalogue
        .run(move |cat| store::connect(&cat, &account, rebuild))
        .await?;
    sync.access.lock().await.replace(CachedToken {
        verified: false,
        access,
        expires: Instant::now() + Duration::from_secs(20 * 60),
    });
    sync.set_error(None);
    Ok(())
}

#[tauri::command]
pub(crate) async fn catalogue_sync_cancel_preview(sync: State<'_, Sync>) -> Result<()> {
    sync.preview.lock().await.take();
    Ok(())
}

#[tauri::command]
pub(crate) async fn catalogue_sync_disconnect(
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
) -> Result<()> {
    if let Some(running) = sync.cancel.lock().map_err(err)?.as_ref() {
        running.cancel();
    }
    let _guard = sync.gate.lock().await;
    disconnect(&catalogue, &sync).await
}

#[tauri::command]
pub(crate) async fn catalogue_sync_remove_device(
    app: AppHandle,
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
    device: String,
) -> Result<()> {
    let _guard = sync
        .gate
        .try_lock()
        .map_err(|_| "Catalogue sync is busy. Try again shortly.")?;
    let state = catalogue
        .run(|cat| store::state_on(&cat.connect()?))
        .await?;
    if !state.enabled || state.consent_required || state.blocked.is_some() {
        return Err("Connect to Google Drive before removing a device.".into());
    }
    let account = state.account.ok_or("Disconnected")?;
    let remote = sync.active_drive(&app, &catalogue, &account).await?;
    worker::remove_device(&catalogue, &remote, &device).await
}

async fn disconnect(catalogue: &Catalogue, sync: &Sync) -> Result<()> {
    catalogue
        .run(move |cat| {
            let mut db = cat.connect()?;
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            tx.execute("UPDATE sync_state SET enabled=0 WHERE row=1", [])
                .map_err(err)?;
            tx.execute(
                "UPDATE sync_credentials SET consent_required=1 WHERE row=1",
                [],
            )
            .map_err(err)?;
            tx.commit().map_err(err)
        })
        .await?;
    sync.access.lock().await.take();
    sync.preview.lock().await.take();
    sync.set_error(None);
    auth::remove(catalogue.root().to_owned()).await
}

#[tauri::command]
pub(crate) async fn catalogue_sync_recheck(
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
) -> Result<()> {
    let _guard = sync
        .gate
        .try_lock()
        .map_err(|_| "Catalogue sync is busy. Try again shortly.")?;
    catalogue
        .run(|cat| {
            cat.connect()?
                .execute(
                    "UPDATE sync_state SET blocked=NULL,cursor=NULL WHERE row=1",
                    [],
                )
                .map_err(err)?;
            Ok(())
        })
        .await?;
    sync.set_error(None);
    Ok(())
}

#[tauri::command]
pub(crate) async fn catalogue_sync_run(
    automatic: Option<bool>,
    app: AppHandle,
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
) -> Result<Status> {
    let Ok(guard) = sync.gate.try_lock() else {
        return status(&catalogue, &sync).await;
    };
    let state = catalogue
        .run(|cat| store::state_on(&cat.connect()?))
        .await?;
    if let Some(account) = state
        .account
        .filter(|_| state.enabled && !state.consent_required && state.blocked.is_none())
    {
        let key = account.clone();
        let due = catalogue
            .run(move |cat| {
                store::schedule(
                    &cat.connect()?,
                    &key,
                    crate::persistence::now(),
                    automatic.unwrap_or(false),
                    state.last_sync,
                )
            })
            .await?;
        if !due {
            drop(guard);
            return status(&catalogue, &sync).await;
        }
        let task = crate::tasks::begin(&app, "sync.transfer");
        let token = CancellationToken::new();
        sync.cancel.lock().map_err(err)?.replace(token.clone());
        // Keep the gate until any in-flight database work finishes. Dropping the
        // exchange future would leave spawn_blocking transactions running.
        let result = sync
            .exchange(&app, &catalogue, &account, token.clone())
            .await;
        let result = (!token.is_cancelled()).then_some(result);
        sync.cancel.lock().map_err(err)?.take();
        if let Some(task) = task {
            match &result {
                Some(Err(error))
                    if automatic == Some(true) && crate::network::is_transport(error) =>
                {
                    task.status("ended", Some("connection"))
                }
                Some(result) => task.result(result.is_ok()),
                None => task.status("cancelled", None),
            }
        }
        if let Some(result) = result {
            if let Err(error) = result {
                if error == store::REVOKED {
                    disconnect(&catalogue, &sync).await?;
                }
                if error == drive::REAUTHORIZE || error == WRONG_ACCOUNT {
                    sync.access.lock().await.take();
                    catalogue
                        .run(|cat| {
                            cat.connect()?
                                .execute(
                                    "UPDATE sync_credentials SET consent_required=1 WHERE row=1",
                                    [],
                                )
                                .map_err(err)?;
                            Ok(())
                        })
                        .await?;
                }
                if error == HISTORY_LOST
                    || error == CHECKSUM_MISMATCH
                    || error.starts_with("Invalid catalogue sync")
                    || error.starts_with("Google Drive contains a catalogue sync format")
                {
                    let problem = error.clone();
                    catalogue
                        .run(move |cat| {
                            cat.connect()?
                                .execute("UPDATE sync_state SET blocked=?1 WHERE row=1", [problem])
                                .map_err(err)?;
                            Ok(())
                        })
                        .await?;
                }
                if automatic == Some(true) && crate::network::is_transport(&error) {
                    catalogue
                        .run(move |cat| {
                            cat.connect()?
                                .execute("DELETE FROM sync_schedule WHERE account=?1", [account])
                                .map_err(err)?;
                            Ok(())
                        })
                        .await?;
                    sync.set_error(Some("Waiting for connection".into()));
                } else {
                    sync.set_error(Some(error));
                }
            } else {
                sync.set_error(None);
            }
        }
    }
    drop(guard);
    status(&catalogue, &sync).await
}

#[tauri::command]
pub(crate) async fn catalogue_sync_conflicts(
    catalogue: State<'_, Catalogue>,
) -> Result<Vec<store::Conflict>> {
    catalogue.run(|cat| store::conflicts(&cat.connect()?)).await
}

#[tauri::command]
pub(crate) async fn catalogue_sync_resolve(
    app: AppHandle,
    catalogue: State<'_, Catalogue>,
    sync: State<'_, Sync>,
    key: protocol::Entity,
    field: String,
    value: Value,
) -> Result<()> {
    let _guard = sync
        .gate
        .try_lock()
        .map_err(|_| "Catalogue sync is busy. Try again shortly.")?;
    catalogue
        .run(move |cat| store::resolve(&cat, key, field, value))
        .await?;
    let _ = app.emit("catalogue-sync-updated", ());
    Ok(())
}
