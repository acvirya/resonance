use super::{
    Operation, Provider, YoutubeResolver, base_args, parse_youtube_entries, search_query, strings,
};
use crate::{diagnostics, models::Track};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

const PAGE_SIZE: usize = 30;
const MAX_OFFSET: usize = 30_000;
const ARTIST_PAGE_SIZE: usize = 20;

mod music;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub source: ArtistSource,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistCursor {
    pub music_offset: Option<usize>,
    pub channels_offset: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ArtistPage {
    pub artists: Vec<Artist>,
    pub next: Option<ArtistCursor>,
}

struct ArtistSourcePage {
    artists: Vec<Artist>,
    next: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtistSource {
    YoutubeMusic,
    #[default]
    Youtube,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtistSearchMode {
    Youtube,
    Newpipe,
    YoutubeMusic,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistTracks {
    pub name: String,
    pub source: ArtistSource,
    pub tracks: Vec<Track>,
    pub next_offset: Option<usize>,
    pub previous_offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_mode: Option<ArtistSearchMode>,
}

impl YoutubeResolver {
    pub async fn search_artists(
        &self,
        query: &str,
        cursor: Option<ArtistCursor>,
    ) -> Result<ArtistPage, String> {
        let query = search_query(query)?;
        let cursor = cursor.unwrap_or(ArtistCursor {
            music_offset: Some(0),
            channels_offset: Some(0),
        });
        let offsets = [cursor.music_offset, cursor.channels_offset];
        if offsets.iter().all(Option::is_none)
            || offsets
                .into_iter()
                .flatten()
                .any(|offset| offset > MAX_OFFSET || !offset.is_multiple_of(ARTIST_PAGE_SIZE))
        {
            return Err("Invalid artist search page".into());
        }
        let search = |offset, source| async move {
            match offset {
                Some(offset) => self
                    .search_artist_source(query, source, offset)
                    .await
                    .map(Some),
                None => Ok(None),
            }
        };
        let _permit = self
            .youtube("youtube.artists", super::scheduler::Priority::Interactive)
            .await;
        let music = search(cursor.music_offset, ArtistSource::YoutubeMusic).await;
        let channels = search(cursor.channels_offset, ArtistSource::Youtube).await;
        if !matches!(&music, Ok(Some(_))) && !matches!(&channels, Ok(Some(_))) {
            let errors = [("YouTube Music", music.err()), ("YouTube", channels.err())];
            return Err(errors
                .into_iter()
                .filter_map(|(name, error)| error.map(|error| format!("{name}: {error}")))
                .collect::<Vec<_>>()
                .join("\n"));
        }
        let mut artists = Vec::new();
        let mut seen = HashSet::new();
        let mut collect = |result: Result<Option<ArtistSourcePage>, String>, offset| match result {
            Ok(Some(page)) => {
                artists.extend(
                    page.artists
                        .into_iter()
                        .filter(|artist| seen.insert(artist.id.clone())),
                );
                page.next
            }
            Err(_) => offset,
            Ok(None) => None,
        };
        let next = ArtistCursor {
            music_offset: collect(music, cursor.music_offset),
            channels_offset: collect(channels, cursor.channels_offset),
        };
        Ok(ArtistPage {
            artists,
            next: (next.music_offset.is_some() || next.channels_offset.is_some()).then_some(next),
        })
    }

    async fn search_artist_source(
        &self,
        query: &str,
        source: ArtistSource,
        offset: usize,
    ) -> Result<ArtistSourcePage, String> {
        let (mode, metric) = match source {
            ArtistSource::YoutubeMusic => ("music", "search-music-artists"),
            ArtistSource::Youtube => ("channels", "search-channels"),
        };
        diagnostics::measured(Provider::Newpipe.name(), metric, async {
            let json = self
                .bridge("search-artists", &[query, mode, &offset.to_string()])
                .await?;
            parse_artists(&json, source, offset)
        })
        .await
    }

    pub async fn artist_tracks(
        &self,
        id: &str,
        offset: usize,
        source: ArtistSource,
    ) -> Result<ArtistTracks, String> {
        if !valid_channel_id(id) {
            return Err("Invalid YouTube channel ID".into());
        }
        if offset > MAX_OFFSET || !offset.is_multiple_of(PAGE_SIZE) {
            return Err("Invalid artist catalogue page".into());
        }
        let _permit = self
            .youtube(
                "youtube.artist_tracks",
                super::scheduler::Priority::Interactive,
            )
            .await;
        let catalogue = |source| async move {
            match source {
                ArtistSource::Youtube => self.channel_videos(id, offset).await,
                ArtistSource::YoutubeMusic => self.music_artist_tracks(id, offset, false).await,
            }
        };
        let mut preferred = catalogue(source).await;
        if offset == MAX_OFFSET
            && let Ok(page) = &mut preferred
        {
            page.next_offset = None;
        }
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

    pub async fn search_artist_tracks(
        &self,
        id: &str,
        query: &str,
        offset: usize,
        source: ArtistSource,
        mode: Option<ArtistSearchMode>,
    ) -> Result<ArtistTracks, String> {
        if !valid_channel_id(id) {
            return Err("Invalid YouTube channel ID".into());
        }
        if !offset.is_multiple_of(PAGE_SIZE) || offset.checked_add(PAGE_SIZE + 1).is_none() {
            return Err("Invalid artist search page".into());
        }
        let query = search_query(query)?;
        let _permit = self
            .youtube(
                "youtube.artist_search",
                super::scheduler::Priority::Interactive,
            )
            .await;
        if let Some(mode) = mode {
            return self.artist_search_page(id, query, offset, mode).await;
        }
        // The backup pages count catalogue rows while native search pages count
        // YouTube's matches. Keep the selected mode when following page links.
        let backups = match source {
            ArtistSource::Youtube => [ArtistSearchMode::Newpipe, ArtistSearchMode::YoutubeMusic],
            ArtistSource::YoutubeMusic => {
                [ArtistSearchMode::YoutubeMusic, ArtistSearchMode::Newpipe]
            }
        };
        let mut errors = Vec::new();
        let mut modes = [ArtistSearchMode::Youtube, backups[0], backups[1]];
        if self.policy.preferred(Operation::ChannelSearch) == Provider::Newpipe {
            let index = if backups[0] == ArtistSearchMode::Newpipe {
                1
            } else {
                2
            };
            modes.swap(0, index);
        }
        for mode in modes {
            match self.artist_search_page(id, query, offset, mode).await {
                Ok(page) => {
                    let provider = match mode {
                        ArtistSearchMode::Youtube => Some(Provider::YtDlp),
                        ArtistSearchMode::Newpipe => Some(Provider::Newpipe),
                        ArtistSearchMode::YoutubeMusic => None,
                    };
                    if let Some(provider) = provider {
                        self.policy
                            .confirm(Operation::ChannelSearch, provider)
                            .await;
                    }
                    return Ok(page);
                }
                Err(error) => errors.push(error),
            }
        }
        Err(errors.join("\n"))
    }

    async fn artist_search_page(
        &self,
        id: &str,
        query: &str,
        offset: usize,
        mode: ArtistSearchMode,
    ) -> Result<ArtistTracks, String> {
        let mut page = match mode {
            ArtistSearchMode::Youtube => {
                diagnostics::measured(Provider::YtDlp.name(), "channel-search", async {
                    let mut url = channel_page_url(id, "search");
                    url.query_pairs_mut().append_pair("query", query);
                    let json = self.yt_dlp_channel_page(url, offset).await?;
                    parse_artist_tracks(&json, id, offset, true)
                })
                .await?
            }
            ArtistSearchMode::Newpipe => {
                self.newpipe_artist_tracks(id, offset, "channel-search")
                    .await?
            }
            ArtistSearchMode::YoutubeMusic => self.music_artist_tracks(id, offset, true).await?,
        };
        if mode != ArtistSearchMode::Youtube {
            let query = query.to_lowercase();
            let terms: Vec<_> = query.split_whitespace().collect();
            page.tracks.retain(|track| {
                let title = track.title.to_lowercase();
                terms.iter().all(|term| title.contains(term))
            });
        }
        page.search_mode = Some(mode);
        Ok(page)
    }

    async fn music_artist_tracks(
        &self,
        id: &str,
        offset: usize,
        search: bool,
    ) -> Result<ArtistTracks, String> {
        diagnostics::measured(
            "youtube-music",
            if search {
                "channel-search"
            } else {
                "artist-catalogue"
            },
            self.metadata.artist_catalogue(id, offset, !search),
        )
        .await
    }

    async fn channel_videos(&self, id: &str, offset: usize) -> Result<ArtistTracks, String> {
        self.policy
            .run(Operation::ChannelVideos, |provider| async move {
                match provider {
                    Provider::YtDlp => {
                        diagnostics::measured(provider.name(), "channel-videos", async {
                            let json = self
                                .yt_dlp_channel_page(channel_page_url(id, "videos"), offset)
                                .await?;
                            parse_artist_tracks(&json, id, offset, false)
                        })
                        .await
                    }
                    Provider::Newpipe => {
                        self.newpipe_artist_tracks(id, offset, "channel-videos")
                            .await
                    }
                }
            })
            .await
    }

    async fn newpipe_artist_tracks(
        &self,
        id: &str,
        offset: usize,
        operation: &'static str,
    ) -> Result<ArtistTracks, String> {
        diagnostics::measured(Provider::Newpipe.name(), operation, async {
            let json = self
                .bridge(
                    "channel-videos",
                    &[id, &offset.to_string(), &PAGE_SIZE.to_string()],
                )
                .await?;
            parse_artist_tracks(&json, id, offset, false)
        })
        .await
    }

    async fn yt_dlp_channel_page(&self, url: Url, offset: usize) -> Result<String, String> {
        let range = format!("{}:{}", offset + 1, offset + PAGE_SIZE + 1);
        let mut args = base_args();
        args.extend(strings(&[
            "--flat-playlist",
            "--playlist-items",
            &range,
            "--dump-single-json",
            "--",
            url.as_str(),
        ]));
        let operation = if url.path().ends_with("/search") {
            Operation::ChannelSearch
        } else {
            Operation::ChannelVideos
        };
        self.yt_dlp(operation, &args).await
    }
}

fn channel_page_url(id: &str, tab: &str) -> Url {
    Url::parse(&format!("https://www.youtube.com/channel/{id}/{tab}")).unwrap()
}

pub(crate) fn valid_channel_id(id: &str) -> bool {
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

fn parse_artists(
    json: &str,
    source: ArtistSource,
    offset: usize,
) -> Result<ArtistSourcePage, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let entries = value["entries"]
        .as_array()
        .ok_or("The artist response contains no entries")?;
    let next = (entries.len() > ARTIST_PAGE_SIZE && offset < MAX_OFFSET)
        .then_some(offset + ARTIST_PAGE_SIZE);
    let artists = entries
        .iter()
        .take(ARTIST_PAGE_SIZE)
        .filter_map(|entry| {
            let id = channel_id(entry["url"].as_str()?)?;
            let name = entry["name"].as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let avatar_url = entry["thumbnail"]
                .as_str()
                .and_then(crate::artwork::avatar_url)
                .map(str::to_owned);
            Some(Artist {
                id,
                name: name.to_owned(),
                avatar_url,
                source,
            })
        })
        .collect();
    Ok(ArtistSourcePage { artists, next })
}

fn parse_artist_tracks(
    json: &str,
    id: &str,
    offset: usize,
    check_owners: bool,
) -> Result<ArtistTracks, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    if value["channel_id"]
        .as_str()
        .or_else(|| value["id"].as_str())
        != Some(id)
    {
        return Err("The YouTube channel ID does not match".into());
    }
    let entries = value["entries"]
        .as_array()
        .ok_or("The channel response contains no entries")?;
    let name = value["channel"]
        .as_str()
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    let limit = entries.len().min(PAGE_SIZE);
    let tracks = if check_owners {
        let owned: Vec<_> = entries[..limit]
            .iter()
            .filter(|entry| entry["channel_id"].as_str().is_none_or(|owner| owner == id))
            .cloned()
            .collect();
        parse_youtube_entries(&owned, false, PAGE_SIZE)
    } else {
        parse_youtube_entries(entries, false, PAGE_SIZE)
    };
    Ok(ArtistTracks {
        name,
        source: ArtistSource::Youtube,
        tracks,
        next_offset: (entries.len() > PAGE_SIZE).then_some(offset + PAGE_SIZE),
        previous_offset: offset.checked_sub(PAGE_SIZE),
        search_mode: None,
    })
}
