use crate::models::{AudioSource, Track};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::Accessor;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use walkdir::WalkDir;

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
            has_embedded_cover: Some(tag.map(|t| !t.pictures().is_empty()).unwrap_or(false)),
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

/// Perintah Tauri yang dipanggil dari frontend untuk memindai sebuah direktori
#[tauri::command]
pub fn scan_music_folder(folder_path: String) -> Vec<Track> {
    let mut tracks = Vec::new();
    let root = Path::new(&folder_path);

    if !root.exists() || !root.is_dir() {
        return tracks;
    }

    // Telusuri folder secara rekursif
    for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_file() {
            if let Some(track) = parse_audio_file(path) {
                tracks.push(track);
            }
        }
    }

    tracks
}