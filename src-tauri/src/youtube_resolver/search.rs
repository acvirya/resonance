use super::{
    Operation, Provider, YoutubeResolver, base_args, merge_search, parse_youtube_entries,
    search_query, strings,
};
use crate::{diagnostics, models::Track};
use serde::Serialize;
use serde_json::Value;

const PAGE_SIZE: usize = 20;
const MUSIC_SONGS_FILTER: &str = "Eg-KAQwIARAAGAAgACgAMABqChAEEAUQAxAKEAk=";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSearchPage {
    pub tracks: Vec<Track>,
    pub previous_offset: Option<usize>,
    pub next_offset: Option<usize>,
}

struct SourcePage {
    tracks: Vec<Track>,
    has_more: bool,
}

impl YoutubeResolver {
    pub async fn search(&self, query: &str, music: bool) -> Result<Vec<Track>, String> {
        let query = search_query(query)?;
        let _permit = self
            .youtube("youtube.search", super::scheduler::Priority::Interactive)
            .await;
        let page = self.search_source(query, 0, music).await?;
        Ok(page.tracks)
    }

    pub async fn search_all(&self, query: &str, offset: usize) -> Result<TrackSearchPage, String> {
        let query = search_query(query)?;
        if !offset.is_multiple_of(PAGE_SIZE) || offset.checked_add(PAGE_SIZE + 1).is_none() {
            return Err("Invalid track search page".into());
        }
        let _permit = self
            .youtube("youtube.search", super::scheduler::Priority::Interactive)
            .await;
        let music = self.search_source(query, offset, true).await;
        let videos = self.search_source(query, offset, false).await;
        let has_more = [&music, &videos]
            .into_iter()
            .any(|page| page.as_ref().is_ok_and(|page| page.has_more));
        if offset != 0 && !has_more {
            match (&music, &videos) {
                (Ok(page), Err(error)) | (Err(error), Ok(page)) if page.tracks.is_empty() => {
                    return Err(error.clone());
                }
                _ => {}
            }
        }
        let tracks = merge_search(
            music.map(|page| page.tracks),
            videos.map(|page| page.tracks),
        )?;
        Ok(TrackSearchPage {
            tracks,
            previous_offset: offset.checked_sub(PAGE_SIZE),
            next_offset: has_more.then_some(offset + PAGE_SIZE),
        })
    }

    async fn search_source(
        &self,
        query: &str,
        offset: usize,
        music: bool,
    ) -> Result<SourcePage, String> {
        let metric = if music {
            "search-music"
        } else {
            "search-video"
        };
        self.policy
            .run(
                if music {
                    Operation::MusicSearch
                } else {
                    Operation::VideoSearch
                },
                |provider| async move {
                    diagnostics::measured(provider.name(), metric, async {
                        let output = match provider {
                            Provider::YtDlp => self.search_primary(query, offset, music).await?,
                            Provider::Newpipe => {
                                self.bridge(
                                    "search",
                                    &[
                                        query,
                                        if music { "music" } else { "videos" },
                                        &offset.to_string(),
                                        &PAGE_SIZE.to_string(),
                                    ],
                                )
                                .await?
                            }
                        };
                        let value: Value =
                            serde_json::from_str(&output).map_err(|e| e.to_string())?;
                        let entries = value["entries"]
                            .as_array()
                            .ok_or("The search response contains no entries")?;
                        Ok(SourcePage {
                            tracks: parse_youtube_entries(entries, false, PAGE_SIZE),
                            has_more: entries.len() > PAGE_SIZE,
                        })
                    })
                    .await
                },
            )
            .await
    }

    async fn search_primary(
        &self,
        query: &str,
        offset: usize,
        music: bool,
    ) -> Result<String, String> {
        let target = if music {
            let mut url = reqwest::Url::parse("https://music.youtube.com/search").unwrap();
            url.query_pairs_mut()
                .append_pair("q", query)
                .append_pair("sp", MUSIC_SONGS_FILTER);
            url.to_string()
        } else {
            format!("ytsearchall:{query}")
        };
        // The extra row signals that another page exists without a second request.
        let range = format!("{}:{}", offset + 1, offset + PAGE_SIZE + 1);
        let mut args = base_args();
        args.extend(strings(&[
            "--flat-playlist",
            "--playlist-items",
            &range,
            "--dump-single-json",
            "--",
            &target,
        ]));
        let operation = if music {
            Operation::MusicSearch
        } else {
            Operation::VideoSearch
        };
        self.yt_dlp(operation, &args).await
    }
}
