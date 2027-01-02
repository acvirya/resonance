//! Application update checks share a schedule and a single pending offer.
#[cfg(any(test, target_os = "android"))]
pub mod android;
#[cfg(desktop)]
pub mod desktop;

use serde::Serialize;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{Emitter, Manager};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: String,
    pub version: String,
    pub notes: String,
    pub rollback: bool,
}
struct Pending {
    offer: Offer,
    #[cfg(desktop)]
    update: tauri_plugin_updater::Update,
}

fn configured(app: &tauri::AppHandle) -> bool {
    #[cfg(desktop)]
    return !desktop::public_key(app).is_empty();
    #[cfg(target_os = "android")]
    return !cfg!(debug_assertions) && app.package_info().version.pre.as_str().starts_with("beta.");
}

#[derive(Default)]
pub struct Updates {
    pending: Mutex<Option<Pending>>,
    busy: AtomicBool,
}
struct Busy<'a>(&'a AtomicBool);
impl<'a> Busy<'a> {
    fn acquire(value: &'a AtomicBool) -> Result<Self> {
        value
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "An update is already in progress")?;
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
        configured: configured(&app),
        current_version: app.package_info().version.to_string(),
        offer: state
            .pending
            .lock()
            .map_err(err)?
            .as_ref()
            .map(|pending| pending.offer.clone()),
    })
}
enum Check {
    Manual { rollback: bool },
    Scheduled,
}

async fn check(app: &tauri::AppHandle, state: &Updates, mode: Check) -> Result<Option<Offer>> {
    let _busy = Busy::acquire(&state.busy)?;
    if matches!(mode, Check::Scheduled) && state.pending.lock().map_err(err)?.is_some() {
        return Ok(None);
    }
    let rollback = matches!(mode, Check::Manual { rollback: true });
    if !configured(app) {
        return Err("Updates are unavailable for this build".into());
    }
    let _slot = crate::tasks::other(app, "updates.check").await;
    #[cfg(desktop)]
    let pending = desktop::fetch(app, rollback).await?;
    #[cfg(target_os = "android")]
    let pending = android::fetch(app, rollback).await?;
    let offer = pending.as_ref().map(|pending| pending.offer.clone());
    *state.pending.lock().map_err(err)? = pending;
    if matches!(mode, Check::Scheduled)
        && let Some(offer) = &offer
    {
        let _ = app.emit("update-available", offer);
    }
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
        check(&app, &state, Check::Manual { rollback }),
    )
    .await
}

pub fn start_checks(app: tauri::AppHandle) {
    if configured(&app) {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            loop {
                let _ = crate::network::subscribe().wait_for(|online| *online).await;
                let state = app.state::<Updates>();
                let result = crate::diagnostics::measured(
                    "release",
                    "scheduled-check",
                    check(&app, &state, Check::Scheduled),
                )
                .await;
                if result
                    .as_ref()
                    .is_err_and(|error| crate::network::is_transport(error))
                {
                    crate::network::wait().await;
                } else {
                    tokio::time::sleep(Duration::from_secs(86_400)).await;
                }
            }
        });
    }
}
