//! Storage contract shared by desktop extraction and local recommendation clients.
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod analysis;
mod codec;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod extractor;
#[cfg(windows)]
pub(crate) mod package;
mod settings;
mod store;
mod tagging;

#[cfg(test)]
pub(crate) use codec::{Precision, encode as encode_sections};
pub(crate) use codec::{Section, decode as decode_sections};
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) use extractor::Worker;
pub(crate) use settings::Settings;
pub(crate) use store::install;
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) use store::interaction;
pub(crate) use tagging::{Tag, Tier, TrackTags, VERSION as TAG_VERSION};

use crate::{catalogue::Catalogue, persistence::now};
#[cfg(any(target_os = "windows", target_os = "linux"))]
use serde::{Deserialize, Serialize};
#[cfg(any(target_os = "windows", target_os = "linux"))]
use tauri::Manager;
use tauri::{AppHandle, Runtime, State};
pub(crate) const PROFILE: &str = "mert95m-a7cf91bf-sections-v1";
pub(crate) const WIDTH: usize = 768;
pub(crate) const SECTION_WIDTH: usize = WIDTH * 3;
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) const CHUNK_SAMPLES: usize = 120_000;
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) const RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1_000;
type Result<T> = std::result::Result<T, String>;

fn export(root: &std::path::Path, path: &std::path::Path) -> Result<()> {
    crate::persistence::snapshot::export(
        root,
        &root.join("data/local.db"),
        path,
        0x5243_4841,
        include_str!("snapshot.sql"),
    )
}

#[tauri::command]
pub(crate) async fn recommendation_export(
    app: AppHandle,
    catalogue: State<'_, Catalogue>,
    path: std::path::PathBuf,
) -> Result<()> {
    use crate::persistence::document::Document;
    let document = Document::for_write(&app, path)?;
    let document = catalogue
        .run(move |cat| {
            export(cat.root(), document.path())?;
            Ok(document)
        })
        .await?;
    document.publish(&app).await
}

#[tauri::command]
pub(crate) async fn recommendation_track_details(
    catalogue: State<'_, Catalogue>,
    youtube_id: String,
) -> Result<Option<store::TrackDetails>> {
    crate::models::validate_youtube_id(&youtube_id)?;
    catalogue
        .run(move |cat| store::track_details(&cat.connect()?, &youtube_id, now()))
        .await
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use rusqlite::{Connection, params};

    #[test]
    fn export_keeps_active_feature_links_and_deduplicates_shared_payloads() {
        let root = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(root.path()).unwrap();
        let db = catalogue.connect().unwrap();
        for id in ["snapshot001", "snapshot002", "snapshot003"] {
            db.execute(
                "INSERT INTO tracks(youtube_id,json,title,artist,album,duration) VALUES(?1,'{}',?1,'','',0)",
                [id],
            ).unwrap();
        }
        db.execute(
            "INSERT INTO feature_payloads VALUES('shared',?1,3,1,'{}',X'01',X'02'),
             ('expired',?1,4,0,'{}',X'03',X'04')",
            [PROFILE],
        )
        .unwrap();
        for (id, sha, expiry) in [
            ("snapshot001", "shared", None),
            ("snapshot002", "shared", Some(now() + 60_000)),
            ("snapshot003", "expired", Some(now() - 60_000)),
        ] {
            db.execute(
                "INSERT INTO feature_links VALUES(?1,?2,?3,?4)",
                params![id, PROFILE, sha, expiry],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO feature_tags VALUES('shared',?1,?2,'{\"genres\":[],\"moods\":[]}'),
               ('expired',?1,?2,'{\"genres\":[],\"moods\":[]}')",
            params![PROFILE, tagging::VERSION],
        )
        .unwrap();
        let path = output.path().join("features.sqlite");
        export(root.path(), &path).unwrap();
        let archive = Connection::open(path).unwrap();
        let count = |table| {
            archive.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get::<_, u32>(0)
            })
        };
        assert_eq!(count("feature_links").unwrap(), 2);
        assert_eq!(count("feature_payloads").unwrap(), 1);
        assert_eq!(count("feature_tags").unwrap(), 1);
        let tag_version: String = archive
            .query_row(
                "SELECT version FROM feature_tags WHERE audio_sha='shared'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tag_version, tagging::VERSION);
        assert!(count("settings").is_err());
        assert!(count("feature_jobs").is_err());
        let section: Vec<u8> = archive
            .query_row("SELECT sections FROM feature_payloads", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(section, [2]);
    }
}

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
    tagging_available: bool,
    tagging_error: Option<String>,
    gpu_device: Option<String>,
    gpu_package_available: bool,
    counts: store::Counts,
    worker: extractor::Status,
    controls: extractor::Controls,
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
    let tagging = worker.tagging_available();
    let tagging_error = worker.tagging_error().map(str::to_owned);
    let gpu_device = worker.gpu_device().await.map(str::to_owned);
    let gpu_package_available = worker.gpu_package_available();
    let worker = worker.inner().clone();
    catalogue
        .run(move |cat| {
            let db = cat.connect()?;
            let time = now();
            let settings = settings::Settings::read(&db)?;
            let next_run = settings::get(&db, settings::NEXT_RUN)?.and_then(|n| n.parse().ok());
            let (worker, controls, next_run) =
                worker.snapshot(&settings, store::ready(&db, time, tagging)? > 0, next_run)?;
            Ok(ExtractionStatus {
                available,
                tagging_available: tagging,
                tagging_error,
                gpu_device,
                gpu_package_available,
                counts: store::counts(&db, time, tagging)?,
                worker,
                controls,
                jobs: store::queue(&db, offset, tagging)?,
                next_run,
            })
        })
        .await
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub(crate) async fn recommendation_benchmark(
    app: tauri::AppHandle,
    worker: State<'_, std::sync::Arc<Worker>>,
    catalogue: State<'_, Catalogue>,
) -> Result<extractor::Benchmark> {
    worker.inner().clone().benchmark(&app, &catalogue).await
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub(crate) async fn recommendation_retained_extractions(
    catalogue: State<'_, Catalogue>,
    after: Option<String>,
) -> Result<store::RetainedExtractions> {
    if let Some(after) = &after {
        crate::models::validate_youtube_id(after)?;
    }
    catalogue
        .run(move |cat| store::retained(&cat.connect()?, after.as_deref(), now()))
        .await
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub(crate) async fn recommendation_delete_retained_extractions(
    worker: State<'_, std::sync::Arc<Worker>>,
    catalogue: State<'_, Catalogue>,
    id: Option<String>,
) -> Result<usize> {
    if let Some(id) = &id {
        crate::models::validate_youtube_id(id)?;
    }
    let removed = catalogue
        .run(move |cat| store::delete_retained(&mut cat.connect()?, id.as_deref(), now()))
        .await?;
    worker.wake.notify_one();
    Ok(removed)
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
            let worker = worker.inner().clone();
            catalogue
                .run(move |cat| {
                    let db = cat.connect()?;
                    worker.run_now(
                        &settings::Settings::read(&db)?,
                        store::ready(&db, now(), worker.tagging_available())? > 0,
                    )
                })
                .await?;
        }
        ExtractionAction::Cancel => worker.cancel(),
        ExtractionAction::Download { id } => {
            crate::models::validate_youtube_id(&id)?;
            if !worker.available() {
                return Err("The desktop MERT package is unavailable".into());
            }
            let tagging = worker.tagging_available();
            catalogue
                .run(move |cat| store::request_audio(&cat.connect()?, &id, tagging))
                .await?;
        }
    }
    worker.wake.notify_one();
    Ok(())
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
