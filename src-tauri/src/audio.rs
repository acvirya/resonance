use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use serde::Serialize;
use std::fs::File;
use std::sync::Mutex;
use std::time::Duration;
use tauri::State;

#[derive(Debug, Default, Serialize)]
pub struct AudioStatus {
    position: f64,
    is_playing: bool,
    is_finished: bool,
    file_path: Option<String>,
}

pub struct AudioPlayer {
    // Handle harus hidup selama audio masih diputar.
    _sink_handle: MixerDeviceSink,
    player: Player,
    current_file_path: Option<String>,
}

impl AudioPlayer {
    pub fn new() -> Result<Self, String> {
        let sink_handle = DeviceSinkBuilder::open_default_sink()
            .map_err(|error| format!("Gagal mengakses perangkat audio: {error}"))?;
        let player = Player::connect_new(sink_handle.mixer());

        Ok(Self {
            _sink_handle: sink_handle,
            player,
            current_file_path: None,
        })
    }

    pub fn play_file(&mut self, file_path: &str, volume: f32) -> Result<(), String> {
        // Siapkan file sebelum menghentikan audio lama.
        let file = File::open(file_path)
            .map_err(|error| format!("Tidak dapat membuka '{file_path}': {error}"))?;
        let source = Decoder::try_from(file)
            .map_err(|error| format!("Gagal mendekode '{file_path}': {error}"))?;

        self.player.set_volume(volume);
        self.player.stop();
        self.player.append(source);
        self.player.play();
        self.current_file_path = Some(file_path.to_owned());
        Ok(())
    }

    pub fn toggle_playback(&self) -> bool {
        if self.player.empty() {
            return false;
        }

        if self.player.is_paused() {
            self.player.play();
            true
        } else {
            self.player.pause();
            false
        }
    }

    pub fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    pub fn seek(&self, seconds: f64) -> Result<f64, String> {
        if !seconds.is_finite() || seconds < 0.0 || seconds >= u64::MAX as f64 {
            return Err("Posisi seek tidak valid".to_owned());
        }
        if self.player.empty() {
            return Err("Audio tidak tersedia untuk di-seek".to_owned());
        }

        self.player
            .try_seek(Duration::from_secs_f64(seconds))
            .map_err(|error| format!("Gagal seek audio: {error}"))?;

        Ok(self.player.get_pos().as_secs_f64())
    }

    pub fn status(&self) -> AudioStatus {
        let empty = self.player.empty();
        AudioStatus {
            position: self.player.get_pos().as_secs_f64(),
            is_playing: !empty && !self.player.is_paused(),
            is_finished: empty && self.current_file_path.is_some(),
            file_path: self.current_file_path.clone(),
        }
    }
}

struct AudioEngine {
    player: Option<AudioPlayer>,
    volume: f32,
}

pub struct AudioState {
    inner: Mutex<AudioEngine>,
}

impl AudioState {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(AudioEngine {
                player: None,
                volume: 0.8,
            }),
        }
    }
}

impl Default for AudioState {
    fn default() -> Self {
        Self::new()
    }
}

fn checked_volume(volume: f32) -> Result<f32, String> {
    if !volume.is_finite() {
        return Err("Volume harus berupa angka yang valid".to_owned());
    }
    Ok(volume.clamp(0.0, 1.0))
}

#[tauri::command(async)]
pub fn play_audio(
    state: State<'_, AudioState>,
    file_path: String,
    volume: f32,
) -> Result<(), String> {
    if file_path.trim().is_empty() {
        return Err("Path file audio kosong".to_owned());
    }
    let volume = checked_volume(volume)?;
    let mut engine = state.inner.lock().map_err(|_| "Audio state terkunci".to_owned())?;

    if engine.player.is_none() {
        let player = AudioPlayer::new()?;
        player.set_volume(engine.volume);
        engine.player = Some(player);
    }

    // Perbarui volume tersimpan hanya jika file berhasil dimuat.
    if let Some(player) = engine.player.as_mut() {
        player.play_file(&file_path, volume)?;
        engine.volume = volume;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn toggle_playback(state: State<'_, AudioState>) -> Result<bool, String> {
    let engine = state.inner.lock().map_err(|_| "Audio state terkunci".to_owned())?;
    Ok(engine.player.as_ref().is_some_and(AudioPlayer::toggle_playback))
}

#[tauri::command(async)]
pub fn set_audio_volume(state: State<'_, AudioState>, volume: f32) -> Result<(), String> {
    let volume = checked_volume(volume)?;
    let mut engine = state.inner.lock().map_err(|_| "Audio state terkunci".to_owned())?;
    engine.volume = volume;
    if let Some(player) = engine.player.as_ref() {
        player.set_volume(volume);
    }
    Ok(())
}

#[tauri::command(async)]
pub fn seek_audio(state: State<'_, AudioState>, seconds: f64) -> Result<f64, String> {
    let engine = state.inner.lock().map_err(|_| "Audio state terkunci".to_owned())?;
    let player = engine
        .player
        .as_ref()
        .ok_or_else(|| "Belum ada audio yang dimuat".to_owned())?;
    player.seek(seconds)
}

#[tauri::command(async)]
pub fn get_audio_position(state: State<'_, AudioState>) -> Result<f64, String> {
    let engine = state.inner.lock().map_err(|_| "Audio state terkunci".to_owned())?;
    Ok(engine.player.as_ref().map_or(0.0, |player| player.status().position))
}

#[tauri::command(async)]
pub fn get_audio_status(state: State<'_, AudioState>) -> Result<AudioStatus, String> {
    let engine = state.inner.lock().map_err(|_| "Audio state terkunci".to_owned())?;
    Ok(engine.player.as_ref().map_or_else(AudioStatus::default, AudioPlayer::status))
}

