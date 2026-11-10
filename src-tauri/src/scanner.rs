use crate::models::{AudioSource, Track};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::Accessor;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use walkdir::WalkDir;
use serde::Serialize;
use tauri::Emitter;
use base64::Engine;
use std::path::PathBuf;

/// Fungsi bantuan untuk menghasilkan ID unik yang stabil berdasarkan path file
fn generate_track_id(path: &str) -> String {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// Memindai satu file audio fisik dan mengekstrak metadatanya
fn parse_audio_file(path: &Path) -> Option<Track> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    match extension.as_str() {
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" => {}
        _ => return None, // Bukan format audio yang didukung
    }

    let file_path_str = path.to_string_lossy().to_string();
    let file_id = generate_track_id(&file_path_str);

    // Ambil nama file tanpa ekstensi sebagai fallback jika ID3 tag tidak memiliki judul
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Title")
        .to_string();

    // Baca metadata menggunakan Lofty
    if let Ok(tagged_file) = Probe::open(path).and_then(|p| p.read()) {
        let properties = tagged_file.properties();
        let duration = properties.duration().as_secs_f64();
        let bitrate = properties.audio_bitrate();

        let tag = tagged_file.primary_tag().or_else(|| tagged_file.first_tag());

        let title = tag
            .and_then(|t| t.title().as_deref().map(String::from))
            .unwrap_or(fallback_title);

        let artist = tag.and_then(|t| t.artist().as_deref().map(String::from));
        let album = tag.and_then(|t| t.album().as_deref().map(String::from));
        let genre = tag.and_then(|t| t.genre().as_deref().map(String::from));
        let track_number = tag.and_then(|t| t.track());
        let disc_number = tag.and_then(|t| t.disk());

        let file_size = std::fs::metadata(path).ok().map(|m| m.len());

        Some(Track {
            id: file_id,
            source: AudioSource::Local,
            title,
            artist,
            album,
            duration,
            file_path: Some(file_path_str),
            youtube_id: None,
            album_artist: None,
            year: None,
            genre,
            track_number,
            disc_number,
            format: Some(extension),
            bitrate,
            file_size,
            cover_url: None, // Akan kita bahas di langkah visualisasi cover
            has_embedded_cover: Some(
                tag.map(|t| !t.pictures().is_empty()).unwrap_or(false)
                    || path.parent().and_then(find_external_cover).is_some(),
            ),
            is_favorite: Some(false),
            play_count: Some(0),
            date_added: Some(chrono_timestamp()),
        })
    } else {
        None
    }
}

fn chrono_timestamp() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Payload event yang dikirim ke frontend secara real-time saat memindai
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub count: usize,
    pub current_file: String,
}
/// Perintah asinkron yang berjalan di background thread tanpa membekukan UI
#[tauri::command]
pub async fn scan_music_folder(
    app: tauri::AppHandle,
    folder_path: String,
) -> Result<Vec<Track>, String> {
    // Jalankan pekerjaan berat membaca disk di thread pool terpisah
    tauri::async_runtime::spawn_blocking(move || {
        let mut tracks = Vec::new();
        let root = Path::new(&folder_path);
        if !root.exists() || !root.is_dir() {
            return Ok(tracks);
        }
        let mut scanned_count = 0;
        for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.is_file() {
                if let Some(track) = parse_audio_file(path) {
                    scanned_count += 1;
                    // Kirim update ke frontend setiap 10 lagu agar UI tahu progresnya
                    if scanned_count % 10 == 0 || scanned_count == 1 {
                        let _ = app.emit(
                            "scan_progress",
                            ScanProgress {
                                count: scanned_count,
                                current_file: track.title.clone(),
                            },
                        );
                    }
                    tracks.push(track);
                }
            }
        }
        // Kirim update terakhir saat selesai
        let _ = app.emit(
            "scan_progress",
            ScanProgress {
                count: scanned_count,
                current_file: "Selesai!".to_string(),
            },
        );
        Ok(tracks)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Perintah on-demand untuk mengekstrak gambar sampul dari satu file audio
#[tauri::command]
pub async fn get_track_cover(file_path: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = Path::new(&file_path);
        if !path.exists() {
            return Ok(None);
        }

        // 1. Prioritas Utama: Cek Embedded Cover di dalam file audio
        if let Ok(tagged_file) = Probe::open(path).and_then(|p| p.read()) {
            if let Some(tag) = tagged_file.primary_tag().or_else(|| tagged_file.first_tag()) {
                if let Some(picture) = tag.pictures().first() {
                    let mime_type = match picture.mime_type() {
                        Some(m) => m.as_str(),
                        None => "image/jpeg",
                    };
                    let b64 = base64::engine::general_purpose::STANDARD.encode(picture.data());
                    return Ok(Some(format!("data:{};base64,{}", mime_type, b64)));
                }
            }
        }

        // 2. Prioritas Kedua: Cek File Cover Eksternal di folder yang sama
        if let Some(parent) = path.parent() {
            if let Some(cover_file) = find_external_cover(parent) {
                if let Ok(bytes) = std::fs::read(&cover_file) {
                    let ext = cover_file.extension().and_then(|e| e.to_str()).unwrap_or("jpg");
                    let mime_type = match ext.to_lowercase().as_str() {
                        "png" => "image/png",
                        "webp" => "image/webp",
                        _ => "image/jpeg",
                    };
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    return Ok(Some(format!("data:{};base64,{}", mime_type, b64)));
                }
            }
        }

        Ok(None)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Mencari file gambar eksternal di folder yang sama (misal cover.jpg, folder.png, front.jpg)
fn find_external_cover(parent_dir: &Path) -> Option<PathBuf> {
    let candidate_names = [
        "cover.jpg", "cover.jpeg", "cover.png", "cover.webp",
        "folder.jpg", "folder.jpeg", "folder.png",
        "front.jpg", "front.jpeg", "front.png",
        "album.jpg", "album.png", "artwork.jpg",
    ];
    for name in &candidate_names {
        let candidate_path = parent_dir.join(name);
        if candidate_path.is_file() {
            return Some(candidate_path);
        }
    }
    None
}