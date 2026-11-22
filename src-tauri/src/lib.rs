pub mod catalogue;
pub mod desktop;
pub mod diagnostics;
pub mod downloads;
pub mod history;
pub mod media_storage;
pub mod metadata_ai;
pub mod models;
pub mod online;
mod persistence;
mod profile;
mod recovery_test;
pub mod stream_proxy;
pub mod updates;
pub mod youtube_resolver;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();
    #[cfg(feature = "test-tools")]
    let context = {
        let mut context = context;
        if let Some(profile) = std::env::var_os("RESONANCE_TEST_PROFILE") {
            let root = std::path::PathBuf::from(profile);
            assert!(root.is_absolute(), "Test profile must be absolute");
            context.config_mut().identifier = format!(
                "com.virya.resonance-test-{}",
                &crate::persistence::source_key(&root.to_string_lossy())[..12]
            );
            for window in &mut context.config_mut().app.windows {
                window.data_directory = Some(root.join("webview"));
            }
        }
        context
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(desktop::DesktopState::default())
        .manage(updates::Updates::default())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            use tauri::Manager;
            let root = app.path().app_local_data_dir()?.join("music-library");
            #[cfg(feature = "test-tools")]
            let root = std::env::var_os("RESONANCE_TEST_PROFILE")
                .map(|p| std::path::PathBuf::from(p).join("music-library"))
                .unwrap_or(root);
            let Some(lease) = profile::ProfileLease::acquire(&root)? else {
                eprintln!("Resonance is already running for this profile.");
                app.handle().exit(0);
                return Ok(());
            };
            app.manage(lease);
            let installed = app.path().resource_dir()?.join("online");
            let tools = if cfg!(debug_assertions) && !installed.join("ready").is_file() {
                youtube_resolver::Tools::default()
            } else {
                youtube_resolver::Tools::bundled(&installed)
            };
            let resolver = youtube_resolver::YoutubeResolver::new(tools);
            let catalogue = catalogue::Catalogue::new(&root).map_err(std::io::Error::other)?;
            app.manage(catalogue.audio_cache());
            catalogue.start_maintenance();
            let metadata =
                metadata_ai::MetadataAi::new(resolver.clone()).map_err(std::io::Error::other)?;
            metadata.start(app.handle().clone(), catalogue.clone());
            app.manage(metadata);
            app.manage(catalogue.storage().clone());
            app.manage(catalogue.clone());
            app.manage(resolver.clone());
            app.manage(
                online::OnlineState::with_catalogue(resolver, catalogue)
                    .map_err(std::io::Error::other)?,
            );
            desktop::setup(app)?;
            // Open the WebView only after native state and the profile are ready.
            let window = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == "main")
                .ok_or_else(|| std::io::Error::other("Missing main window configuration"))?;
            tauri::WebviewWindowBuilder::from_config(app.handle(), window)?.build()?;
            updates::start_checks(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            use tauri::Manager;
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<desktop::DesktopState>().hide_on_close() && window.hide().is_ok()
                {
                    api.prevent_close();
                } else {
                    window.app_handle().exit(0);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            metadata_ai::metadata_settings,
            metadata_ai::metadata_set_key,
            metadata_ai::metadata_set_auto,
            metadata_ai::metadata_set_model,
            metadata_ai::metadata_models,
            metadata_ai::metadata_model_routes,
            metadata_ai::metadata_resume,
            metadata_ai::metadata_jobs,
            metadata_ai::metadata_enqueue,
            metadata_ai::metadata_remove_job,
            metadata_ai::metadata_clear_queue,
            metadata_ai::metadata_dismiss,
            metadata_ai::metadata_approve,
            metadata_ai::metadata_approve_all,
            metadata_ai::metadata_edit,
            metadata_ai::metadata_reset,
            metadata_ai::metadata_usage,
            online::diagnostics_export,
            updates::update_status,
            updates::update_check,
            updates::update_install,
            catalogue::batch::track_batch,
            catalogue::batch::playlist_memberships_many,
            catalogue::backup::catalogue_export,
            catalogue::backup::catalogue_import,
            catalogue::backup::catalogue_preview,
            catalogue::backups::catalogue_backups,
            media_storage::audit::catalogue_audit,
            media_storage::audit::cancel_catalogue_audit,
            media_storage::usage::storage_usage,
            history::undo_history,
            history::undo_change,
            catalogue::commands::playlist_catalogue,
            catalogue::commands::playlist_mutate,
            catalogue::commands::playlist_memberships,
            catalogue::commands::library_query,
            catalogue::commands::automatic_download_candidates,
            media_storage::commands::available_audio_ids,
            catalogue::commands::library_action,
            catalogue::commands::library_import,
            catalogue::commands::library_tracks,
            catalogue::commands::library_remove,
            catalogue::commands::delete_download,
            catalogue::commands::library_migrate_asset,
            media_storage::commands::library_cover,
            catalogue::commands::library_migrate_playlist,
            catalogue::commands::library_migration,
            desktop::desktop_status,
            desktop::set_close_behavior,
            desktop::set_mini_player,
            desktop::hide_to_tray,
            desktop::notify_track,
            online::search_online,
            online::search_online_artists,
            online::online_artist_tracks,
            online::resolve_stream,
            online::prepare_stream,
            online::cancel_prepared_stream,
            online::consume_prepared_stream,
            online::online_metadata,
            online::online_status,
            online::download_track,
            online::cancel_download,
            media_storage::commands::configure_audio_cache,
            media_storage::commands::audio_cache_status,
            media_storage::commands::clear_audio_cache,
        ])
        .run(context)
        .expect("error while running tauri application");
}
