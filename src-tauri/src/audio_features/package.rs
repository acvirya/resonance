//! The signed application pins the exact optional Windows bundle, including native code.
use super::Result;
use crate::{catalogue::Catalogue, media_storage::usage, persistence::err};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::Manager;
use tokio::{io::AsyncWriteExt, sync::Mutex};

const URL: &str = "https://github.com/acvirya/resonance/releases/download/v0.1.2-beta.4/Resonance-MERT-Windows-x64.zip";
const BYTES: u64 = 864_338_244;
const HASH: &str = "e28a5b7fb577131eb8e85c1f402d05f4638e762b6069569cb09b35e0d63858a3";
const FILES: &[&str] = &[
    "ATTRIBUTION.txt",
    "manifest.json",
    "mert-fp16.onnx",
    "mert-fp32.onnx",
    "mood-probe.json",
    "onnxruntime-LICENSE",
    "onnxruntime-ThirdPartyNotices.txt",
    "onnxruntime.dll",
    "onnxruntime_providers_cuda.dll",
    "onnxruntime_providers_shared.dll",
    "probes.json",
    "RESONANCE-HEAD-LICENSE.txt",
];

pub(crate) fn path(root: &Path) -> PathBuf {
    root.join("recommendation-mert95m")
}

fn verify(size: u64, hash: &str) -> Result<()> {
    if size != BYTES || hash != HASH {
        return Err("MERT package integrity check failed. Please retry.".into());
    }
    Ok(())
}

fn publish(archive: &Path, root: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(err)?).map_err(err)?;
    let staging = tempfile::tempdir_in(root).map_err(err)?;
    for name in FILES {
        let mut entry = zip.by_name(&format!("./{name}")).map_err(err)?;
        let mut file = File::create_new(staging.path().join(name)).map_err(err)?;
        std::io::copy(&mut entry, &mut file).map_err(err)?;
        file.sync_all().map_err(err)?;
    }
    fs::rename(staging.path(), path(root)).map_err(err)
}

#[tauri::command]
pub(crate) async fn install_mert(app: tauri::AppHandle) -> Result<()> {
    static INSTALLING: Mutex<()> = Mutex::const_new(());
    let _guard = INSTALLING
        .try_lock()
        .map_err(|_| "A download is already running.")?;
    let root = app.state::<Catalogue>().root().to_owned();
    if path(&root).exists() {
        return Err("MERT is already installed. Quit and reopen Resonance.".into());
    }
    let task = crate::tasks::begin(&app, "audio_features.install");
    usage::ensure_space(&root, BYTES * 2)?;
    let staging = tempfile::tempdir_in(&root).map_err(err)?;
    let archive = staging.path().join("mert.zip");
    let slot = app
        .state::<crate::tasks::Tasks>()
        .other(
            "audio_features.download",
            task.as_ref().map(crate::tasks::Job::id),
        )
        .await;
    let response = reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(90))
        .build()
        .map_err(err)?
        .get(URL)
        .send()
        .await
        .map_err(err)?
        .error_for_status()
        .map_err(err)?;
    let mut stream = response.bytes_stream();
    let mut file = tokio::fs::File::create(&archive).await.map_err(err)?;
    let mut size = 0;
    let mut digest = Sha256::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(err)?;
        size += chunk.len() as u64;
        if size > BYTES {
            return Err("Unexpected MERT package size.".into());
        }
        digest.update(&chunk);
        file.write_all(&chunk).await.map_err(err)?;
    }
    drop(slot);
    file.flush().await.map_err(err)?;
    drop(file);
    verify(size, &format!("{:x}", digest.finalize()))?;
    tokio::task::spawn_blocking(move || {
        let result = publish(&archive, &root);
        drop(staging);
        result
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_corruption_and_incomplete_installations() {
        assert!(verify(BYTES - 1, HASH).is_err());
        assert!(verify(BYTES, "corrupt").is_err());
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("test.zip");
        let mut archive = zip::ZipWriter::new(File::create(&file).unwrap());
        archive
            .start_file(
                "./ATTRIBUTION.txt",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        archive.finish().unwrap();
        assert!(publish(&file, root.path()).is_err());
        assert!(!path(root.path()).exists());
    }

    #[test]
    fn release_archive_loads_in_a_fresh_profile() {
        let Some(archive) = std::env::var_os("RESONANCE_TEST_MERT_ZIP") else {
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let archive = Path::new(&archive);
        let mut digest = Sha256::new();
        let size = std::io::copy(&mut File::open(archive).unwrap(), &mut digest).unwrap();
        verify(size, &format!("{:x}", digest.finalize())).unwrap();
        publish(archive, root.path()).unwrap();
        let worker = super::super::Worker::new(path(root.path()), "ffmpeg".into());
        assert!(worker.available() && worker.tagging_available());
    }
}
