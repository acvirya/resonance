use super::{
    OnlineState, Provider, Tools, base_args, fallback, parse_youtube_entries, search_query, strings,
};
use crate::{diagnostics, models::Track, music_metadata::MusicMetadata};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

const PAGE_SIZE: usize = 30;
const MAX_OFFSET: usize = 30_000;

mod music;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub source: ArtistSource,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtistSource {
    YoutubeMusic,
    #[default]
    Youtube,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistTracks {
    pub name: String,
    pub source: ArtistSource,
    pub tracks: Vec<Track>,
    pub next_offset: Option<usize>,
    pub previous_offset: Option<usize>,
}

impl Tools {
    pub async fn search_artists(&self, query: &str) -> Result<Vec<Artist>, String> {
        let query = search_query(query)?;
        let (music, channels) = tokio::join!(
            self.search_artist_source(query, ArtistSource::YoutubeMusic),
            self.search_artist_source(query, ArtistSource::Youtube),
        );
        match (music, channels) {
            (Err(music), Err(channels)) => {
                Err(format!("YouTube Music: {music}\nYouTube: {channels}"))
            }
            (music, channels) => {
                let mut seen = HashSet::new();
                Ok(music
                    .unwrap_or_default()
                    .into_iter()
                    .chain(channels.unwrap_or_default())
                    .filter(|artist| seen.insert(artist.id.clone()))
                    .collect())
            }
        }
    }

    async fn search_artist_source(
        &self,
        query: &str,
        source: ArtistSource,
    ) -> Result<Vec<Artist>, String> {
        let (mode, metric) = match source {
            ArtistSource::YoutubeMusic => ("music", "search-music-artists"),
            ArtistSource::Youtube => ("channels", "search-channels"),
        };
        diagnostics::measured(Provider::Newpipe.name(), metric, async {
            let json = self.bridge("search-artists", &[query, mode]).await?;
            parse_artists(&json, source)
        })
        .await
    }

    pub async fn artist_tracks(
        &self,
        id: &str,
        offset: usize,
        source: ArtistSource,
        music: &MusicMetadata,
    ) -> Result<ArtistTracks, String> {
        if !valid_channel_id(id) {
            return Err("ID channel YouTube tidak valid".into());
        }
        if offset > MAX_OFFSET || !offset.is_multiple_of(PAGE_SIZE) {
            return Err("Halaman katalog artis tidak valid".into());
        }
        let catalogue = |source| async move {
            match source {
                ArtistSource::Youtube => self.channel_videos(id, offset).await,
                ArtistSource::YoutubeMusic => {
                    diagnostics::measured(
                        "youtube-music",
                        "artist-catalogue",
                        music.artist_catalogue(id, offset),
                    )
                    .await
                }
            }
        };
        let preferred = catalogue(source).await;
        if offset > 0 || preferred.as_ref().is_ok_and(|page| !page.tracks.is_empty()) {
            return preferred;
        }
        let other = match source {
            ArtistSource::Youtube => ArtistSource::YoutubeMusic,
            ArtistSource::YoutubeMusic => ArtistSource::Youtube,
        };
        match (preferred, catalogue(other).await) {
            (_, Ok(page)) if !page.tracks.is_empty() => Ok(page),
            (Ok(page), _) | (_, Ok(page)) => Ok(page),
            (Err(first), Err(second)) => Err(format!("{first}\n{second}")),
        }
    }

    async fn channel_videos(&self, id: &str, offset: usize) -> Result<ArtistTracks, String> {
        fallback(None, |provider| async move {
            diagnostics::measured(provider.name(), "channel-videos", async {
                let json = match provider {
                    Provider::YtDlp => {
                        let url = format!("https://www.youtube.com/channel/{id}/videos");
                        let range = format!("{}:{}", offset + 1, offset + PAGE_SIZE + 1);
                        let mut args = base_args();
                        args.extend(strings(&[
                            "--flat-playlist",
                            "--playlist-items",
                            &range,
                            "--dump-single-json",
                            "--",
                            &url,
                        ]));
                        self.capture(&self.yt_dlp, &args).await?
                    }
                    Provider::Newpipe => {
                        self.bridge(
                            "channel-videos",
                            &[id, &offset.to_string(), &PAGE_SIZE.to_string()],
                        )
                        .await?
                    }
                };
                parse_artist_tracks(&json, id, offset)
            })
            .await
        })
        .await
        .map(|(_, page)| page)
    }
}

fn valid_channel_id(id: &str) -> bool {
    id.len() == 24
        && id.starts_with("UC")
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn channel_id(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    if url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some("youtube.com" | "www.youtube.com" | "music.youtube.com")
        )
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let mut parts = url.path_segments()?;
    if !matches!(parts.next(), Some("channel" | "browse")) {
        return None;
    }
    let id = parts.next()?;
    valid_channel_id(id).then(|| id.into())
}

fn parse_artists(json: &str, source: ArtistSource) -> Result<Vec<Artist>, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let entries = value["entries"]
        .as_array()
        .ok_or("Respons artis tidak memiliki entries")?;
    Ok(entries
        .iter()
        .take(20)
        .filter_map(|entry| {
            let id = channel_id(entry["url"].as_str()?)?;
            let name = entry["name"].as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let avatar_url = entry["thumbnail"]
                .as_str()
                .filter(|text| {
                    Url::parse(text).ok().is_some_and(|url| {
                        url.scheme() == "https"
                            && url.username().is_empty()
                            && url.password().is_none()
                            && url.port().is_none()
                            && url.host_str().is_some_and(|host| {
                                host == "yt3.ggpht.com"
                                    || host.ends_with(".googleusercontent.com")
                                    || host.ends_with(".ytimg.com")
                            })
                    })
                })
                .map(str::to_owned);
            Some(Artist {
                id,
                name: name.to_owned(),
                avatar_url,
                source,
            })
        })
        .collect())
}

fn parse_artist_tracks(json: &str, id: &str, offset: usize) -> Result<ArtistTracks, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    if value["channel_id"]
        .as_str()
        .or_else(|| value["id"].as_str())
        != Some(id)
    {
        return Err("Identitas channel YouTube tidak cocok".into());
    }
    let entries = value["entries"]
        .as_array()
        .ok_or("Respons channel tidak memiliki entries")?;
    let name = value["channel"]
        .as_str()
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    Ok(ArtistTracks {
        name,
        source: ArtistSource::Youtube,
        tracks: parse_youtube_entries(entries, false, PAGE_SIZE),
        next_offset: (entries.len() > PAGE_SIZE && offset < MAX_OFFSET)
            .then_some(offset + PAGE_SIZE),
        previous_offset: offset.checked_sub(PAGE_SIZE),
    })
}

#[tauri::command]
pub async fn search_online_artists(
    state: tauri::State<'_, OnlineState>,
    query: String,
) -> Result<Vec<Artist>, String> {
    state.tools.search_artists(&query).await
}

#[tauri::command]
pub async fn online_artist_tracks(
    state: tauri::State<'_, OnlineState>,
    channel_id: String,
    offset: usize,
    source: Option<ArtistSource>,
) -> Result<ArtistTracks, String> {
    let mut page = state
        .tools
        .artist_tracks(
            &channel_id,
            offset,
            source.unwrap_or_default(),
            &state.metadata,
        )
        .await?;
    page.tracks = state.with_saved_tracks(page.tracks).await?;
    Ok(page)
}
