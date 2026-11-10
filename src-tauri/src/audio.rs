use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use std::fs::File;
use std::sync::Mutex;
use std::time::Duration;
use tauri::State;

/// Struktur pemutar audio fisik internal
pub struct AudioPlayer {
    _sink_handle: MixerDeviceSink, // Menjaga koneksi ke kartu suara Windows tetap terbuka
    player: Player,                // Pengontrol play, pause, volume, dan seek
    current_file_path: Option<String>,
}

impl AudioPlayer {
    pub fn new() -> Result<Self, String> {
        // Buka kartu suara default komputer
        let sink_handle = DeviceSinkBuilder::open_default_sink()
            .map_err(|e| format!("Gagal mengakses sound card: {}", e))?;

        // Hubungkan Player ke mixer audio
        let player = Player::connect_new(&sink_handle.mixer());

        Ok(Self {
            _sink_handle: sink_handle,
            player,
            current_file_path: None,
        })
    }

    pub fn play_file(&mut self, path_str: &str) -> Result<(), String> {
        let file = File::open(path_str)
            .map_err(|e| format!("Tidak dapat membuka file '{}': {}", path_str, e))?;

        let source = Decoder::try_from(file)
            .map_err(|e| format!("Format audio tidak didukung atau file corrupt: {}", e))?;

        // Hentikan lagu sebelumnya jika sedang berputar
        self.player.stop();

        // Masukkan file baru ke player dan mulai bunyikan!
        self.player.append(source);
        self.player.play();
        self.current_file_path = Some(path_str.to_string());

        Ok(())
    }

    pub fn toggle_playback(&self) -> bool {
        if self.player.is_paused() {
            self.player.play();
            true // Sedang Play
        } else {
            self.player.pause();
            false // Sedang Pause
        }
    }

    pub fn set_volume(&self, volume: f32) {
        // Rodio menerima volume antara 0.0 (hening) hingga 1.0 (100%)
        self.player.set_volume(volume.clamp(0.0, 1.0));
    }

    pub fn seek(&self, seconds: f64) {
        let _ = self.player.try_seek(Duration::from_secs_f64(seconds));
    }

    pub fn get_position(&self) -> f64 {
        self.player.get_pos().as_secs_f64()
    }

    pub fn is_playing(&self) -> bool {
        !self.player.is_paused() && !self.player.empty()
    }
}

/// Global State yang dikelola oleh Tauri dan dilindungi Mutex
pub struct AudioState {
    pub inner: Mutex<Option<AudioPlayer>>,
}

impl AudioState {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }
}

// ==========================================
// TAURI COMMANDS (Dipanggil dari Svelte)
// ==========================================

#[tauri::command]
pub fn play_audio(
    state: State<'_, AudioState>,
    file_path: String,
) -> Result<(), String> {
    let mut guard = state.inner.lock().map_err(|e| e.to_string())?;
    // Inisialisasi AudioPlayer secara lazy saat lagu pertama diputar
    if guard.is_none() {
        *guard = Some(AudioPlayer::new()?);
    }
    if let Some(ref mut player) = *guard {
        player.play_file(&file_path)?;
    }
    Ok(())
}

#[tauri::command]
pub fn toggle_playback(state: State<'_, AudioState>) -> Result<bool, String> {
    let guard = state.inner.lock().map_err(|e| e.to_string())?;
    if let Some(ref player) = *guard {
        Ok(player.toggle_playback())
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub fn set_audio_volume(state: State<'_, AudioState>, volume: f32) -> Result<(), String> {
    let guard = state.inner.lock().map_err(|e| e.to_string())?;
    if let Some(ref player) = *guard {
        player.set_volume(volume);
    }
    Ok(())
}

#[tauri::command]
pub fn seek_audio(state: State<'_, AudioState>, seconds: f64) -> Result<(), String> {
    let guard = state.inner.lock().map_err(|e| e.to_string())?;
    if let Some(ref player) = *guard {
        player.seek(seconds);
    }
    Ok(())
}

#[tauri::command]
pub fn get_audio_position(state: State<'_, AudioState>) -> Result<f64, String> {
    let guard = state.inner.lock().map_err(|e| e.to_string())?;
    if let Some(ref player) = *guard {
        Ok(player.get_position())
    } else {
        Ok(0.0)
    }
}