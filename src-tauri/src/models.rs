use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioSource {
    Local,
    Youtube,
    Bilibili,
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
    /// Source metadata includes information supplied by YouTube Music.
    #[serde(default)]
    pub music_metadata: bool,
    /// An exact lookup succeeded. Search results and artist pages may have only partial metadata.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub music_metadata_resolved: bool,
    /// A song title was supplied, independently of the raw upload title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_title_available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<crate::catalogue::metadata::TrackMetadata>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: f64,

    // 2. Lokasi Fisik / Jaringan
    pub file_path: Option<String>,
    pub youtube_id: Option<String>,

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

pub(crate) fn validate_youtube_id(id: &str) -> Result<(), String> {
    if id.len() != 11
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err("Invalid YouTube ID".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_metadata_is_ignored_and_never_serialized() {
        let track: Track = serde_json::from_value(serde_json::json!({
            "id":"youtube:abcdefghijk", "youtubeId":"abcdefghijk", "source":"youtube",
            "title":"Music title", "rawTitle":"Source title", "artist":"Artist", "album":"Album", "duration":60,
            "albumArtist":"Legacy", "genre":"Rock", "year":"unknown", "trackNumber":1, "discNumber":2
        })).unwrap();
        let value = serde_json::to_value(track).unwrap();
        for key in ["albumArtist", "genre", "year", "trackNumber", "discNumber"] {
            assert!(value.get(key).is_none(), "unexpected field {key}");
        }
        assert_eq!(value["title"], "Music title");
        assert_eq!(value["rawTitle"], "Source title");
        assert_eq!(value["artist"], "Artist");
        assert_eq!(value["album"], "Album");
    }
}
