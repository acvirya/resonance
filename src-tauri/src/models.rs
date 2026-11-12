use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioSource {
    Local,
    Youtube,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    #[serde(default)]
    pub in_library: bool,
    #[serde(default)]
    pub downloaded: bool,
    // 1. Identitas & Sumber
    pub id: String,
    pub source: AudioSource,
    pub title: String,
    /// Source title; Music takes precedence. Never changed by catalogue edits.
    #[serde(default)]
    pub raw_title: Option<String>,
    /// True after an exact YouTube Music metadata lookup.
    #[serde(default)]
    pub music_metadata: bool,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: f64,

    // 2. Lokasi Fisik / Jaringan
    pub file_path: Option<String>,
    pub youtube_id: Option<String>,

    // 3. Metadata Tambahan
    pub album_artist: Option<String>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,

    // 4. Spesifikasi Audio Teknis
    pub format: Option<String>,
    pub bitrate: Option<u32>,
    pub file_size: Option<u64>,

    // 5. Artwork / Sampul
    pub cover_url: Option<String>,
    pub has_embedded_cover: Option<bool>,

    // 6. Data Pengguna
    pub is_favorite: Option<bool>,
    pub play_count: Option<u32>,
    pub date_added: Option<i64>,
}
