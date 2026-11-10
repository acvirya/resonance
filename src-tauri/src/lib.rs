pub mod audio;
pub mod models;
pub mod scanner;

use audio::AudioState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // 1. Kelola State Audio Player di seluruh aplikasi
        .manage(AudioState::new())
        // 2. Daftarkan perintah IPC audio
        .invoke_handler(tauri::generate_handler![
            scanner::scan_music_folder,
            scanner::get_track_cover,
            audio::play_audio,
            audio::toggle_playback,
            audio::set_audio_volume,
            audio::seek_audio,
            audio::get_audio_position,
            audio::get_audio_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

  

