//! Signed application + extractor updates. Channel trust belongs to the release build, never user settings.
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Channel {
    endpoint: String,
    rollback_endpoint: String,
}
fn public_key(app: &tauri::AppHandle) -> String {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}
fn channel() -> Result<Channel> {
    serde_json::from_str(include_str!("../update-channel.json")).map_err(err)
}
fn secure_url(raw: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(raw).map_err(err)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Kanal pembaruan harus memakai HTTPS tanpa kredensial".into());
    }
    Ok(url)
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: String,
    pub version: String,
    pub notes: String,
    pub rollback: bool,
}
#[derive(Default)]
pub struct Updates {
    pending: Mutex<Option<(Offer, Update)>>,
    busy: AtomicBool,
}
struct Busy<'a>(&'a AtomicBool);
impl<'a> Busy<'a> {
    fn acquire(value: &'a AtomicBool) -> Result<Self> {
        value
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "Pembaruan sedang diproses")?;
        Ok(Self(value))
    }
}
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub configured: bool,
    pub current_version: String,
    pub offer: Option<Offer>,
}
#[tauri::command]
pub fn update_status(app: tauri::AppHandle, state: tauri::State<'_, Updates>) -> Result<Status> {
    Ok(Status {
        configured: !public_key(&app).is_empty(),
        current_version: app.package_info().version.to_string(),
        offer: state
            .pending
            .lock()
            .map_err(err)?
            .as_ref()
            .map(|(offer, _)| offer.clone()),
    })
}
async fn check(app: &tauri::AppHandle, state: &Updates, rollback: bool) -> Result<Option<Offer>> {
    let _busy = Busy::acquire(&state.busy)?;
    let config = channel()?;
    if public_key(app).is_empty() {
        return Err("Kanal pembaruan bertanda tangan belum diaktifkan oleh maintainer".into());
    }
    let endpoint = secure_url(if rollback {
        &config.rollback_endpoint
    } else {
        &config.endpoint
    })?;
    let mut builder = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .map_err(err)?
        .timeout(Duration::from_secs(600))
        .configure_client(|client| {
            client.redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() < 5 && secure_url(attempt.url().as_str()).is_ok() {
                    attempt.follow()
                } else {
                    attempt.error("Redirect pembaruan tidak aman")
                }
            }))
        });
    if rollback {
        builder = builder.version_comparator(|current, release| release.version < current);
    }
    let updater = builder.build().map_err(err)?;
    let update = tokio::time::timeout(Duration::from_secs(20), updater.check())
        .await
        .map_err(|_| "Pemeriksaan pembaruan melewati batas waktu")?
        .map_err(err)?;
    // A failed request leaves a previously reviewed offer intact.
    let pending = update
        .map(|update| -> Result<(Offer, Update)> {
            secure_url(update.download_url.as_str())?;
            if update.signature.trim().is_empty() {
                return Err("Tanda tangan paket tidak tersedia".into());
            }
            let offer = Offer {
                id: uuid::Uuid::new_v4().to_string(),
                version: update.version.clone(),
                notes: update
                    .body
                    .clone()
                    .unwrap_or_default()
                    .chars()
                    .take(10_000)
                    .collect(),
                rollback,
            };
            Ok((offer, update))
        })
        .transpose()?;
    let offer = pending.as_ref().map(|(o, _)| o.clone());
    *state.pending.lock().map_err(err)? = pending;
    Ok(offer)
}
#[tauri::command]
pub async fn update_check(
    app: tauri::AppHandle,
    state: tauri::State<'_, Updates>,
    rollback: bool,
) -> Result<Option<Offer>> {
    crate::diagnostics::measured(
        "release",
        if rollback {
            "check-rollback"
        } else {
            "check-update"
        },
        check(&app, &state, rollback),
    )
    .await
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    received: u64,
    total: Option<u64>,
    phase: &'static str,
}
#[tauri::command]
pub async fn update_install(
    app: tauri::AppHandle,
    state: tauri::State<'_, Updates>,
    online: tauri::State<'_, crate::online::OnlineState>,
    offer_id: String,
) -> Result<()> {
    let _busy = Busy::acquire(&state.busy)?;
    let update = {
        let pending = state.pending.lock().map_err(err)?;
        pending
            .as_ref()
            .filter(|(offer, _)| offer.id == offer_id)
            .map(|(_, update)| update.clone())
            .ok_or("Pembaruan berubah. Periksa kembali sebelum memasang.")?
    };
    secure_url(update.download_url.as_str())?;
    let library = online.library()?.clone();
    // Backup must succeed before any installer can change the application.
    library
        .run(|db| db.automatic_backup("before-update", true))
        .await?;
    library
        .run(|db| crate::storage_usage::ensure_space(db.root(), 1024 * 1024 * 1024))
        .await?;
    let mut received = 0u64;
    let mut last = Instant::now();
    let limit = tokio::sync::Notify::new();
    let download = update.download(
        |bytes, total| {
            received = received.saturating_add(bytes as u64);
            if received > 512 * 1024 * 1024 || total.is_some_and(|n| n > 512 * 1024 * 1024) {
                limit.notify_one();
            }
            if last.elapsed() >= Duration::from_millis(200) {
                let _ = app.emit(
                    "update-progress",
                    Progress {
                        received,
                        total,
                        phase: "downloading",
                    },
                );
                last = Instant::now();
            }
        },
        || {},
    );
    let bytes = tokio::select! {
        _ = limit.notified() => return Err("Paket pembaruan melampaui 512 MB".into()),
        result = download => result.map_err(err)?,
    };
    if bytes.len() > 512 * 1024 * 1024 {
        return Err("Paket pembaruan melampaui 512 MB".into());
    }
    // Plugin download and install both verify the signature and its signed version.
    update.verify(&bytes).map_err(err)?;
    let _ = app.emit(
        "update-progress",
        Progress {
            received: bytes.len() as u64,
            total: Some(bytes.len() as u64),
            phase: "installing",
        },
    );
    tauri::async_runtime::spawn_blocking(move || update.install(bytes).map_err(err))
        .await
        .map_err(err)??;
    Ok(())
}
pub fn start_checks(app: tauri::AppHandle) {
    if !public_key(&app).is_empty() {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            loop {
                let state = app.state::<Updates>();
                let has_offer = state
                    .pending
                    .lock()
                    .map(|pending| pending.is_some())
                    .unwrap_or(true);
                if !has_offer {
                    let _ = crate::diagnostics::measured(
                        "release",
                        "scheduled-check",
                        check(&app, &state, false),
                    )
                    .await;
                }
                tokio::time::sleep(Duration::from_secs(86_400)).await;
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_urls_and_single_writer_guard() {
        for url in [
            "http://example.com/release",
            "file:///installer.exe",
            "https://user:secret@example.com/release",
        ] {
            assert!(secure_url(url).is_err());
        }
        assert!(
            secure_url("https://github.com/acvirya/resonance/releases/latest/download/latest.json")
                .is_ok()
        );
        let busy = AtomicBool::new(false);
        let guard = Busy::acquire(&busy).unwrap();
        assert!(Busy::acquire(&busy).is_err());
        drop(guard);
        assert!(Busy::acquire(&busy).is_ok());
        assert!(channel().is_ok());
    }
}
