//! Storage contract shared by desktop extraction and local recommendation clients.
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod analysis;
mod codec;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod extractor;
pub(crate) mod ranking;
mod settings;
mod store;

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) use extractor::Worker;
pub(crate) use store::install;
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) use store::interaction;

use crate::{catalogue::Catalogue, persistence::now};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, State};
pub(crate) const PROFILE: &str = "mert95m-a7cf91bf-sections-v1";
pub(crate) const WIDTH: usize = 768;
pub(crate) const SECTION_WIDTH: usize = WIDTH * 3;
pub(crate) const CHUNK_SAMPLES: usize = 120_000;
pub(crate) const RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1_000;
type Result<T> = std::result::Result<T, String>;

#[tauri::command]
pub(crate) async fn recommendation_settings(
    catalogue: State<'_, Catalogue>,
) -> Result<settings::Settings> {
    catalogue
        .run(|cat| settings::Settings::read(&cat.connect()?))
        .await
}

#[tauri::command]
pub(crate) async fn recommendation_set_settings<R: Runtime>(
    app: AppHandle<R>,
    catalogue: State<'_, Catalogue>,
    value: settings::Settings,
) -> Result<settings::Settings> {
    let (value, was_enabled) = catalogue
        .run(move |cat| {
            let mut db = cat.connect()?;
            let tx = db.transaction().map_err(|e| e.to_string())?;
            let old = settings::Settings::read(&tx)?;
            value.write(&tx)?;
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            if value.extraction_enabled
                && (!old.extraction_enabled || old.schedule != value.schedule)
            {
                settings::put(
                    &tx,
                    settings::NEXT_RUN,
                    &value.schedule.next(now()).to_string(),
                )?;
            }
            tx.commit().map_err(|e| e.to_string())?;
            Ok((value, old.extraction_enabled))
        })
        .await?;
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if let Some(worker) = app.try_state::<std::sync::Arc<Worker>>() {
        if was_enabled && !value.extraction_enabled {
            worker.cancel();
        }
        worker.wake.notify_one();
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let _ = (app, was_enabled);
    Ok(value)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExtractionStatus {
    available: bool,
    gpu_device: Option<String>,
    gpu_package_available: bool,
    counts: store::Counts,
    worker: extractor::Status,
    jobs: Vec<store::QueueRow>,
    next_run: Option<i64>,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub(crate) async fn recommendation_extraction_status(
    worker: State<'_, std::sync::Arc<Worker>>,
    catalogue: State<'_, Catalogue>,
    offset: u32,
) -> Result<ExtractionStatus> {
    let available = worker.available();
    let gpu_device = worker.gpu_device().await.map(str::to_owned);
    let gpu_package_available = worker.gpu_package_available();
    let worker = worker.status();
    catalogue
        .run(move |cat| {
            let db = cat.connect()?;
            Ok(ExtractionStatus {
                available,
                gpu_device,
                gpu_package_available,
                counts: store::counts(&db, now())?,
                worker,
                jobs: store::queue(&db, offset)?,
                next_run: settings::get(&db, settings::NEXT_RUN)?.and_then(|n| n.parse().ok()),
            })
        })
        .await
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub(crate) async fn recommendation_benchmark(
    worker: State<'_, std::sync::Arc<Worker>>,
    catalogue: State<'_, Catalogue>,
) -> Result<extractor::Benchmark> {
    worker.inner().clone().benchmark(&catalogue).await
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub(crate) enum ExtractionAction {
    Check,
    Run,
    Cancel,
    Download { id: String },
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub(crate) async fn recommendation_extraction_action(
    worker: State<'_, std::sync::Arc<Worker>>,
    catalogue: State<'_, Catalogue>,
    action: ExtractionAction,
) -> Result<()> {
    match action {
        ExtractionAction::Check => {
            catalogue
                .run(|cat| store::request_scan(&cat.connect()?))
                .await?
        }
        ExtractionAction::Run => {
            let ready = catalogue
                .run(|cat| {
                    let db = cat.connect()?;
                    Ok(SettingsForRun::check(&db)?)
                })
                .await?;
            if !worker.available() || !ready {
                return Err(
                    "Enable extraction and provide at least one ready track before running".into(),
                );
            }
            worker.run_now();
        }
        ExtractionAction::Cancel => worker.cancel(),
        ExtractionAction::Download { id } => {
            crate::models::validate_youtube_id(&id)?;
            if !worker.available() {
                return Err("The desktop MERT package is unavailable".into());
            }
            catalogue
                .run(move |cat| store::request_audio(&cat.connect()?, &id))
                .await?;
        }
    }
    worker.wake.notify_one();
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
struct SettingsForRun;
#[cfg(any(target_os = "windows", target_os = "linux"))]
impl SettingsForRun {
    fn check(db: &rusqlite::Connection) -> Result<bool> {
        Ok(settings::Settings::read(db)?.extraction_enabled && store::ready(db, now())? > 0)
    }
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub(crate) async fn recommendation_interaction(
    catalogue: State<'_, Catalogue>,
    ids: Vec<String>,
) -> Result<()> {
    if ids.len() > 500 {
        return Err("Too many analysis interactions in one batch".into());
    }
    catalogue
        .run(move |cat| {
            let db = cat.connect()?;
            let timestamp = now();
            for id in ids {
                store::interaction(&db, &id, timestamp)?;
            }
            Ok(())
        })
        .await
}
