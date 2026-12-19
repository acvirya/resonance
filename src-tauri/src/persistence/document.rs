//! Adapt picker documents to filesystem-based backup and export workers.
use super::Result;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

pub(crate) struct Document {
    path: PathBuf,
    #[cfg(target_os = "android")]
    staged: Option<android::Staged>,
}

impl Document {
    pub(crate) fn for_write(_app: &AppHandle, path: PathBuf) -> Result<Self> {
        #[cfg(target_os = "android")]
        if let Some(uri) = path.to_str().filter(|p| p.starts_with("content://")) {
            return android::stage(_app, uri);
        }
        Ok(Self {
            path,
            #[cfg(target_os = "android")]
            staged: None,
        })
    }

    pub(crate) async fn for_read(app: &AppHandle, path: PathBuf, _max_bytes: u64) -> Result<Self> {
        let document = Self::for_write(app, path)?;
        #[cfg(target_os = "android")]
        if let Some(stage) = &document.staged {
            android::transfer(
                app,
                "readDocument",
                serde_json::json!({"uri": stage.uri, "path": document.path, "maxBytes": _max_bytes}),
            )
            .await?;
        }
        Ok(document)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) async fn publish(self, _app: &AppHandle) -> Result<()> {
        #[cfg(target_os = "android")]
        if let Some(stage) = &self.staged {
            android::transfer(
                _app,
                "writeDocument",
                serde_json::json!({"uri": stage.uri, "path": self.path}),
            )
            .await?;
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
pub(crate) use android::plugin as android_plugin;

#[cfg(target_os = "android")]
mod android {
    use super::{Document, Result};
    use crate::persistence::err;
    use tauri::{AppHandle, Manager, Wry, plugin};

    struct DocumentPicker(plugin::PluginHandle<Wry>);

    pub(super) struct Staged {
        pub(super) uri: String,
        _directory: tempfile::TempDir,
    }

    pub(crate) fn plugin() -> plugin::TauriPlugin<Wry> {
        plugin::Builder::new("resonance-document-picker")
            .setup(|app, api| {
                let handle =
                    api.register_android_plugin("com.virya.tauri_app", "DocumentPlugin")?;
                app.manage(DocumentPicker(handle));
                Ok(())
            })
            .build()
    }

    pub(super) fn stage(app: &AppHandle, uri: &str) -> Result<Document> {
        let cache = app.path().app_cache_dir().map_err(err)?;
        std::fs::create_dir_all(&cache).map_err(err)?;
        let directory = tempfile::Builder::new()
            .prefix("resonance-document-")
            .tempdir_in(cache)
            .map_err(err)?;
        Ok(Document {
            path: directory.path().join("document"),
            staged: Some(Staged {
                uri: uri.into(),
                _directory: directory,
            }),
        })
    }

    pub(super) async fn transfer(
        app: &AppHandle,
        command: &str,
        args: serde_json::Value,
    ) -> Result<()> {
        let _: serde_json::Value = app
            .state::<DocumentPicker>()
            .0
            .run_mobile_plugin_async(command, args)
            .await
            .map_err(err)?;
        Ok(())
    }
}
