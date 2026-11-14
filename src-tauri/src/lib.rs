pub mod audio_cache;
pub mod catalogue;
pub mod desktop;
pub mod downloads;
pub mod history;
pub mod library;
pub mod models;
pub mod music_metadata;
pub mod online;
mod recovery_test;
pub mod storage_audit;
pub mod storage_usage;
pub mod stream_proxy;
pub mod track_batch;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(desktop::DesktopState::default())
        .setup(|app| {
            desktop::setup(app)?;
            use tauri::Manager;
            let installed = app.path().resource_dir()?.join("online");
            let tools = if cfg!(debug_assertions) && !installed.join("ready").is_file() {
                online::Tools::default()
            } else {
                online::Tools::bundled(&installed)
            };
            let cache = audio_cache::AudioCache::new(
                &app.path().app_local_data_dir()?.join("music-library"),
            )
            .map_err(std::io::Error::other)?;
            cache.library.start_maintenance();
            app.manage(
                online::OnlineState::with_cache(tools, cache).map_err(std::io::Error::other)?,
            );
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
            track_batch::track_batch,
            track_batch::playlist_memberships_many,
            catalogue::catalogue_export,
            catalogue::catalogue_import,
            storage_audit::catalogue_audit,
            storage_audit::cancel_catalogue_audit,
            storage_usage::storage_usage,
            history::undo_history,
            history::undo_change,
            library::playlist_catalogue,
            library::playlist_mutate,
            library::playlist_memberships,
            library::library_query,
            library::available_audio_ids,
            library::library_action,
            library::library_import,
            library::library_tracks,
            library::library_remove,
            library::delete_download,
            library::library_migrate_asset,
            library::library_cover,
            library::library_migrate_playlist,
            library::library_migration,
            desktop::desktop_status,
            desktop::set_close_behavior,
            desktop::set_mini_player,
            desktop::hide_to_tray,
            desktop::notify_track,
            online::search_online,
            online::resolve_stream,
            online::prepare_stream,
            online::cancel_prepared_stream,
            online::consume_prepared_stream,
            online::online_metadata,
            online::online_status,
            online::download_track,
            online::cancel_download,
            online::configure_audio_cache,
            online::audio_cache_status,
            online::clear_audio_cache,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
