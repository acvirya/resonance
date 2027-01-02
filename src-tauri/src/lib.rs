#[cfg(target_os = "android")]
mod android;
mod artwork;
mod audio_features;
pub mod catalogue;
pub mod catalogue_actions;
mod catalogue_sync;
#[cfg(desktop)]
pub mod desktop;
pub mod diagnostics;
pub mod downloads;
mod event_log;
pub mod history;
pub mod llm_metadata;
pub mod media_storage;
pub mod models;
mod network;
pub mod online;
mod persistence;
pub mod playback;
mod profile;
mod recommendation;
mod recovery_test;
mod subscriptions;
mod tasks;
#[cfg(any(desktop, target_os = "android"))]
pub mod updates;
#[cfg(windows)]
mod windows_privileges;
pub mod youtube_resolver;

#[tauri::command]
fn app_platform() -> &'static str {
    std::env::consts::OS
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    if !windows_privileges::allow_startup() {
        return;
    }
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
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        );
    #[cfg(any(desktop, target_os = "android"))]
    let builder = builder.manage(updates::Updates::default());
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(catalogue_sync::android_plugin())
        .plugin(persistence::document::android_plugin());
    #[cfg(desktop)]
    let builder = builder
        .manage(desktop::DesktopState::default())
        .plugin(tauri_plugin_updater::Builder::new().build())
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
        });
    builder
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
            #[cfg(windows)]
            let root = match profile::location::ProfileLocation::startup(&root) {
                Ok((root, location)) => {
                    app.manage(location);
                    root
                }
                Err(error) => {
                    windows_privileges::show_error(&format!(
                        "Could not open the Resonance library. {error}"
                    ));
                    app.handle().exit(1);
                    return Ok(());
                }
            };
            let installed = app.path().resource_dir()?.join("online");
            let tools = if cfg!(debug_assertions) && !installed.join("ready").is_file() {
                youtube_resolver::Tools::default()
            } else {
                youtube_resolver::Tools::bundled(&installed)
            };
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            let models = app.path().resource_dir()?.join("recommendation");
            #[cfg(windows)]
            let models = {
                let installed = audio_features::package::path(&root);
                if installed.is_dir() {
                    installed
                } else {
                    models
                }
            };
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            let extraction = audio_features::Worker::new(models, tools.ffmpeg.clone());
            let tasks = tasks::Tasks::for_app(app.handle().clone());
            app.manage(tasks.clone());
            let mut resolver = youtube_resolver::YoutubeResolver::new(tools);
            resolver.tasks = tasks;
            resolver.load_preferences(&root);
            let catalogue = catalogue::Catalogue::new(&root).map_err(std::io::Error::other)?;
            app.manage(catalogue_sync::Sync::new().map_err(std::io::Error::other)?);
            let events = event_log::EventLog::new(&root).map_err(std::io::Error::other)?;
            events
                .close_sessions("interrupted")
                .map_err(std::io::Error::other)?;
            app.manage(events);
            event_log::start_publisher(app.handle().clone());
            let audio_cache = catalogue.audio_cache();
            app.manage(audio_cache.clone());
            catalogue.start_maintenance();
            let metadata_store = llm_metadata::MetadataStore::new(&catalogue);
            let metadata = llm_metadata::MetadataExtractor::new(resolver.clone())
                .map_err(std::io::Error::other)?;
            if cfg!(desktop) {
                metadata.start(app.handle().clone(), metadata_store.clone());
            }
            app.manage(metadata_store);
            app.manage(metadata);
            app.manage(catalogue.storage().clone());
            app.manage(catalogue.clone());
            app.manage(resolver.clone());
            let subscriptions = subscriptions::Subscriptions::default();
            subscriptions::Subscriptions::install(&catalogue).map_err(std::io::Error::other)?;
            subscriptions.start(app.handle().clone(), catalogue.clone(), resolver.clone());
            app.manage(subscriptions);
            app.manage(
                playback::Playback::new(resolver.clone(), audio_cache)
                    .map_err(std::io::Error::other)?,
            );
            app.manage(downloads::Downloads::new(resolver, catalogue.clone()));
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            {
                app.manage(extraction.clone());
                extraction.start(app.handle().clone(), catalogue);
            }
            #[cfg(desktop)]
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
            #[cfg(any(desktop, target_os = "android"))]
            updates::start_checks(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            network::set_network_online,
            tasks::task_snapshot,
            tasks::task_history,
            app_platform,
            #[cfg(windows)]
            audio_features::package::install_mert,
            #[cfg(windows)]
            profile::location::storage_location,
            #[cfg(windows)]
            profile::location::schedule_storage_move,
            subscriptions::subscription_status,
            subscriptions::subscription_avatar,
            subscriptions::subscription_set,
            subscriptions::subscription_channels,
            subscriptions::subscription_news,
            subscriptions::subscription_filters,
            subscriptions::subscription_configure,
            catalogue_sync::catalogue_sync_status,
            catalogue_sync::catalogue_sync_preview,
            catalogue_sync::catalogue_sync_confirm,
            catalogue_sync::catalogue_sync_cancel_preview,
            catalogue_sync::catalogue_sync_disconnect,
            catalogue_sync::catalogue_sync_remove_device,
            catalogue_sync::catalogue_sync_recheck,
            catalogue_sync::catalogue_sync_run,
            catalogue_sync::catalogue_sync_conflicts,
            catalogue_sync::catalogue_sync_resolve,
            audio_features::recommendation_settings,
            audio_features::recommendation_set_settings,
            recommendation::recommendation_local,
            recommendation::home::home_catalogue,
            recommendation::home::home_listening,
            recommendation::home::home_discovery_seeds,
            recommendation::mixes::home_mixes,
            recommendation::mixes::home_mix_tracks,
            recommendation::taste::home_taste,
            recommendation::recommendation_filter_candidates,
            recommendation::recommendation_excluded,
            recommendation::recommendation_set_excluded,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            audio_features::recommendation_extraction_status,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            audio_features::recommendation_benchmark,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            audio_features::recommendation_retained_extractions,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            audio_features::recommendation_delete_retained_extractions,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            audio_features::recommendation_extraction_action,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            audio_features::recommendation_interaction,
            llm_metadata::metadata_settings,
            llm_metadata::metadata_set_key,
            llm_metadata::metadata_set_openai_auth,
            llm_metadata::metadata_chatgpt_connect,
            llm_metadata::metadata_chatgpt_disconnect,
            llm_metadata::metadata_chatgpt_usage,
            llm_metadata::metadata_set_auto,
            llm_metadata::metadata_set_model,
            llm_metadata::metadata_models,
            llm_metadata::metadata_model_routes,
            llm_metadata::metadata_resume,
            llm_metadata::metadata_jobs,
            llm_metadata::metadata_enqueue,
            llm_metadata::metadata_remove_job,
            llm_metadata::metadata_retry_failed,
            llm_metadata::metadata_clear_queue,
            llm_metadata::metadata_clear_extracted_history,
            llm_metadata::metadata_dismiss,
            llm_metadata::metadata_approve,
            llm_metadata::metadata_approve_all,
            llm_metadata::metadata_edit,
            llm_metadata::metadata_reset,
            llm_metadata::metadata_usage,
            online::diagnostics_export,
            #[cfg(any(desktop, target_os = "android"))]
            updates::update_status,
            #[cfg(any(desktop, target_os = "android"))]
            updates::update_check,
            #[cfg(target_os = "android")]
            updates::android::open_android_release,
            #[cfg(desktop)]
            updates::desktop::update_install,
            catalogue_actions::track_batch,
            catalogue::batch::playlist_intersection,
            catalogue::batch::playlist_tracks_snapshot,
            catalogue::backup::catalogue_export,
            catalogue::backup::catalogue_import,
            catalogue::backup::catalogue_preview,
            catalogue::backups::catalogue_backups,
            media_storage::audit::catalogue_audit,
            media_storage::audit::cancel_catalogue_audit,
            media_storage::usage::storage_usage,
            media_storage::usage::storage_can_resume,
            history::undo_history,
            history::undo_change,
            catalogue::commands::playlist_catalogue,
            catalogue::commands::playlist_mutate,
            catalogue::commands::library_query,
            catalogue::commands::library_counts,
            catalogue::commands::library_title_languages,
            catalogue::commands::automatic_download_candidates,
            media_storage::commands::available_audio_ids,
            catalogue::commands::library_action,
            catalogue::commands::library_import,
            catalogue::commands::library_tracks,
            catalogue::commands::library_migrate_asset,
            media_storage::commands::library_cover,
            catalogue::commands::library_migrate_playlist,
            catalogue::commands::library_migration,
            #[cfg(desktop)]
            desktop::desktop_status,
            #[cfg(desktop)]
            desktop::set_close_behavior,
            #[cfg(desktop)]
            desktop::toggle_mini_player,
            #[cfg(desktop)]
            desktop::notify_track,
            online::search_online,
            online::search_online_artists,
            online::online_artist_tracks,
            online::online_radio,
            playback::resolve_stream,
            playback::update_playback_task,
            playback::confirm_stream_provider,
            playback::reserve_youtube_stream,
            playback::prepare_stream,
            playback::cancel_prepared_stream,
            playback::consume_prepared_stream,
            playback::release_full_stream,
            online::online_metadata,
            online::open_youtube_track,
            online::online_status,
            downloads::download_track,
            downloads::cancel_download,
            event_log::events_append,
            event_log::events_actions,
            event_log::statistics::listening_statistics,
            event_log::events_detail,
            event_log::events_checkpoint,
            event_log::events_export,
            audio_features::recommendation_export,
            audio_features::recommendation_track_details,
            event_log::events_renderer_started,
            media_storage::commands::configure_audio_cache,
            media_storage::commands::audio_cache_status,
            media_storage::commands::clear_audio_cache,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|app, event| {
            use tauri::Manager;
            if matches!(event, tauri::RunEvent::Exit)
                && let Some(log) = app.try_state::<event_log::EventLog>()
                && let Err(error) = log.close_sessions("app_closed")
            {
                eprintln!("Could not close playback history: {error}");
            }
        });
}
