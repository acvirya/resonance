//! One page of anonymous YouTube Music radio, following the watch queue.
use super::{YoutubeResolver, music_metadata::music_track_entry, parse_youtube_entries};
use crate::models::{Track, validate_youtube_id};
use serde::Serialize;
use serde_json::{Value, json};

const MAX_PAGE_TRACKS: usize = 100;

#[derive(Serialize)]
pub struct RadioPage {
    pub tracks: Vec<Track>,
    pub continuation: Option<String>,
}

impl YoutubeResolver {
    pub async fn radio_page(
        &self,
        id: &str,
        continuation: Option<&str>,
    ) -> Result<RadioPage, String> {
        validate_youtube_id(id)?;
        if continuation.is_some_and(|token| !valid_token(token)) {
            return Err("Invalid YouTube Music radio continuation".into());
        }
        // The same body is required for the first page and every continuation.
        let body = json!({
            "videoId": id,
            "playlistId": format!("RDAMVM{id}"),
            "params": "wAEB",
            "enablePersistentPlaylistPanel": true,
            "isAudioOnly": true,
            "tunerSettingValue": "AUTOMIX_SETTING_NORMAL"
        });
        let response = self.metadata.request("next", body, continuation).await?;
        let value: Value = serde_json::from_str(&response).map_err(|error| error.to_string())?;
        parse_page(&value, id, continuation)
    }
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && token.bytes().all(|byte| byte.is_ascii_graphic())
}

fn parse_page(value: &Value, seed: &str, cursor: Option<&str>) -> Result<RadioPage, String> {
    let panel = if cursor.is_some() {
        value.pointer("/continuationContents/playlistPanelContinuation")
    } else {
        value
            .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs")
            .and_then(Value::as_array)
            .and_then(|tabs| tabs.iter().find_map(|tab| {
                tab.pointer("/tabRenderer/content/musicQueueRenderer/content/playlistPanelRenderer")
            }))
    };
    let Some(panel) = panel else {
        if cursor.is_some() {
            return Ok(RadioPage {
                tracks: Vec::new(),
                continuation: None,
            });
        }
        return Err("YouTube Music returned no radio queue".into());
    };
    let entries = panel["contents"]
        .as_array()
        .or_else(|| panel["items"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item.get("playlistPanelVideoRenderer").or_else(|| {
                item.pointer(
                    "/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer",
                )
            })
        })
        .filter(|item| item["videoId"] != seed && item["unplayableText"].is_null())
        .take(MAX_PAGE_TRACKS)
        .map(music_track_entry)
        .collect::<Vec<_>>();
    let continuation = panel["continuations"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|item| {
            item["nextRadioContinuationData"]["continuation"]
                .as_str()
                .or_else(|| item["nextContinuationData"]["continuation"].as_str())
        })
        .filter(|token| valid_token(token) && Some(*token) != cursor)
        .map(str::to_owned);
    Ok(RadioPage {
        tracks: parse_youtube_entries(&entries, true, MAX_PAGE_TRACKS),
        continuation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::youtube_resolver::Tools;
    use axum::{Json, Router, extract::Query, routing::post};
    use std::collections::HashMap;

    const SEED: &str = "abcdefghijk";
    const SONG: &str = "lmnopqrstuv";
    const NEXT: &str = "ABCDEFGHIJK";
    const CURSOR: &str = "page+1=/";

    #[tokio::test]
    #[ignore = "requires access to YouTube Music"]
    async fn continues_anonymous_youtube_music_radio() {
        let resolver = YoutubeResolver::new(Tools::default());
        let seed = "dQw4w9WgXcQ";
        let first = resolver.radio_page(seed, None).await.unwrap();
        assert!(!first.tracks.is_empty());
        let cursor = first.continuation.as_deref().expect("first radio cursor");
        let second = resolver.radio_page(seed, Some(cursor)).await.unwrap();
        assert!(
            second.tracks.iter().any(|track| {
                track.youtube_id.as_deref() != Some(seed)
                    && first.tracks.iter().all(|old| old.id != track.id)
            }),
            "the continuation should yield at least one new track"
        );
    }

    fn row(id: &str, title: &str) -> Value {
        json!({"videoId": id, "title": {"simpleText": title}, "lengthText": {"simpleText": "3:12"}})
    }

    fn first_page() -> Value {
        let panel = json!({
            "contents": [
                {"playlistPanelVideoRenderer": row(SONG, "Radio song")},
                {"playlistPanelVideoRenderer": row(SEED, "Seed")},
                {"playlistPanelVideoRenderer": row(SONG, "Duplicate")},
                {"playlistPanelVideoRenderer": row("invalid", "Invalid ID")},
                {"playlistPanelVideoRenderer": {"videoId": NEXT, "title":{"simpleText":"Unavailable"}, "unplayableText":{}}},
                {"automixPreviewVideoRenderer": {"videoId": NEXT}}
            ],
            "continuations": [{"nextRadioContinuationData": {"continuation": CURSOR}}]
        });
        json!({"contents": {"singleColumnMusicWatchNextResultsRenderer": {"tabbedRenderer":
            {"watchNextTabbedResultsRenderer": {"tabs": [
                {"tabRenderer": {"title":"Lyrics"}},
                {"tabRenderer": {"content": {"musicQueueRenderer": {"content": {"playlistPanelRenderer":panel}}}}}
            ]}}
        }}})
    }

    #[test]
    fn parses_radio_tracks_and_rejects_seed_duplicates_and_unplayable_items() {
        let page = parse_page(&first_page(), SEED, None).unwrap();
        assert_eq!(page.continuation.as_deref(), Some(CURSOR));
        assert_eq!(page.tracks.len(), 1);
        let track = &page.tracks[0];
        assert_eq!(track.youtube_id.as_deref(), Some(SONG));
        assert_eq!(track.title, "Radio song");
        assert_eq!(track.duration, 192.);
        assert_eq!(track.music_title_available, Some(true));
        assert!(parse_page(&json!({}), SEED, None).is_err());
        assert!(
            parse_page(&json!({}), SEED, Some(CURSOR))
                .unwrap()
                .continuation
                .is_none()
        );
    }

    #[tokio::test]
    async fn radio_fetches_one_page_with_the_original_seed_and_encoded_cursor() {
        async fn next(
            Query(query): Query<HashMap<String, String>>,
            Json(body): Json<Value>,
        ) -> Json<Value> {
            assert_eq!(body["context"]["client"]["clientName"], "WEB_REMIX");
            assert_eq!(body["videoId"], SEED);
            assert_eq!(body["playlistId"], format!("RDAMVM{SEED}"));
            assert_eq!(body["params"], "wAEB");
            if !query.contains_key("continuation") {
                return Json(first_page());
            }
            assert_eq!(query["continuation"], CURSOR);
            assert_eq!(query["ctoken"], CURSOR);
            Json(
                json!({"continuationContents": {"playlistPanelContinuation": {
                    "items": [{"playlistPanelVideoWrapperRenderer": {"primaryRenderer":
                        {"playlistPanelVideoRenderer":row(NEXT,"Continued")}}}],
                    "continuations": [{"nextContinuationData": {"continuation":CURSOR}}]
                }}}),
            )
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/next", post(next)))
                .await
                .unwrap();
        });
        let resolver = YoutubeResolver::new(Tools::external("unused".into(), "unused".into()))
            .with_music_endpoint(endpoint);
        let first = resolver.radio_page(SEED, None).await.unwrap();
        let second = resolver
            .radio_page(SEED, first.continuation.as_deref())
            .await
            .unwrap();
        assert_eq!(second.tracks[0].youtube_id.as_deref(), Some(NEXT));
        assert!(second.continuation.is_none());
        assert!(resolver.radio_page(SEED, Some("invalid\n")).await.is_err());
        server.abort();
    }
}
