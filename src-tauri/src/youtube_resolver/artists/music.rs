use super::super::music_metadata::{MusicMetadata, text};
use super::{ArtistSource, ArtistTracks, PAGE_SIZE, parse_youtube_entries};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

impl MusicMetadata {
    pub(super) async fn artist_catalogue(
        &self,
        id: &str,
        offset: usize,
        allow_preview_on_error: bool,
    ) -> Result<ArtistTracks, String> {
        let artist = self.browse(json!({"browseId": id})).await?;
        let (name, sections) = artist_sections(&artist)?;
        let songs = sections
            .iter()
            .find_map(|section| section.get("musicShelfRenderer"));
        let playlist = songs
            .and_then(|shelf| shelf.pointer("/bottomEndpoint/browseEndpoint/browseId"))
            .and_then(Value::as_str)
            .filter(|id| id.starts_with("VL"));
        let entries = match playlist {
            Some(id) => {
                let full =
                    tokio::time::timeout(Duration::from_secs(20), self.artist_songs(id, offset))
                        .await
                        .map_err(|_| String::from("The YouTube Music catalogue request timed out"))
                        .and_then(|result| result);
                match full {
                    Ok(entries) => entries,
                    Err(_) if allow_preview_on_error && offset == 0 => {
                        preview_entries(sections, songs)
                    }
                    Err(error) => return Err(error),
                }
            }
            None => preview_entries(sections, songs)
                .into_iter()
                .skip(offset)
                .take(PAGE_SIZE + 1)
                .collect(),
        };
        Ok(ArtistTracks {
            name,
            source: ArtistSource::YoutubeMusic,
            tracks: parse_youtube_entries(&entries, true, PAGE_SIZE),
            next_offset: (entries.len() > PAGE_SIZE).then_some(offset + PAGE_SIZE),
            previous_offset: offset.checked_sub(PAGE_SIZE),
            search_mode: None,
        })
    }

    async fn artist_songs(&self, playlist: &str, offset: usize) -> Result<Vec<Value>, String> {
        let playlist = self.browse(json!({"browseId": playlist})).await?;
        let mut rows =
            playlist_rows(&playlist).ok_or("The YouTube Music track list is unavailable")?;
        let mut continued;
        let mut tokens = HashSet::new();
        let mut seen = HashSet::new();
        let mut entries = Vec::with_capacity(PAGE_SIZE + 1);
        loop {
            for row in rows {
                let Some(entry) = song_entry(row) else {
                    continue;
                };
                let Some(id) = entry["id"]
                    .as_str()
                    .filter(|id| super::super::video_url(id).is_ok())
                else {
                    continue;
                };
                if seen.insert(id.to_owned()) && seen.len() > offset {
                    entries.push(entry);
                    if entries.len() > PAGE_SIZE {
                        return Ok(entries);
                    }
                }
            }
            let Some(token) = rows.iter().find_map(|row| {
                row.pointer(
                    "/continuationItemRenderer/continuationEndpoint/continuationCommand/token",
                )
                .and_then(Value::as_str)
            }) else {
                return Ok(entries);
            };
            if !tokens.insert(token.to_owned()) {
                return Err("The YouTube Music page repeated".into());
            }
            continued = self.browse(json!({"continuation": token})).await?;
            rows = continued["onResponseReceivedActions"]
                .as_array()
                .and_then(|actions| {
                    actions.iter().find_map(|action| {
                        action
                            .pointer("/appendContinuationItemsAction/continuationItems")?
                            .as_array()
                    })
                })
                .or_else(|| {
                    continued
                        .pointer("/continuationContents/musicPlaylistShelfContinuation/contents")?
                        .as_array()
                })
                .ok_or("The next YouTube Music page is unavailable")?;
        }
    }
}

fn artist_sections(artist: &Value) -> Result<(String, &[Value]), String> {
    let name = [
        "musicImmersiveHeaderRenderer",
        "musicVisualHeaderRenderer",
        "musicHeaderRenderer",
    ]
    .into_iter()
    .map(|key| text(&artist["header"][key]["title"]))
    .find(|name| !name.trim().is_empty())
    .ok_or("The YouTube Music artist profile is unavailable")?;
    let sections = artist
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .or_else(|| artist.pointer("/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents"))
        .and_then(Value::as_array)
        .ok_or("The YouTube Music artist catalogue is unavailable")?;
    Ok((name, sections))
}

fn playlist_rows(playlist: &Value) -> Option<&[Value]> {
    let section_list = playlist
        .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents")
        .or_else(|| playlist.pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents"))?
        .as_array()?;
    section_list.iter().find_map(|section| {
        section
            .pointer("/musicPlaylistShelfRenderer/contents")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
    })
}

fn preview_entries(sections: &[Value], songs: Option<&Value>) -> Vec<Value> {
    if let Some(rows) = songs.and_then(|shelf| shelf["contents"].as_array()) {
        let entries: Vec<_> = rows.iter().filter_map(song_entry).collect();
        if !entries.is_empty() {
            return entries;
        }
    }
    sections
        .iter()
        .filter_map(|section| section.get("musicCarouselShelfRenderer"))
        .filter(|shelf| text(&shelf["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]) == "Videos")
        .filter_map(|shelf| shelf["contents"].as_array())
        .flatten()
        .filter_map(|row| {
            let video = row.get("musicTwoRowItemRenderer")?;
            let id = video.pointer("/navigationEndpoint/watchEndpoint/videoId")?.as_str()?;
            Some(json!({
                "id": id,
                "title": text(&video["title"]),
                "artists": credits(&video["subtitle"]).0,
                "thumbnails": video["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
            }))
        })
        .collect()
}

fn song_entry(row: &Value) -> Option<Value> {
    let song = row.get("musicResponsiveListItemRenderer")?;
    let id = song["playlistItemData"]["videoId"].as_str()?;
    let columns = song["flexColumns"].as_array()?;
    let title = text(&columns.first()?["musicResponsiveListItemFlexColumnRenderer"]["text"]);
    if title.trim().is_empty() {
        return None;
    }
    let mut artists = Vec::new();
    let mut album = None;
    for column in columns.iter().skip(1) {
        let (names, release) =
            credits(&column["musicResponsiveListItemFlexColumnRenderer"]["text"]);
        for name in names {
            if !artists.contains(&name) {
                artists.push(name);
            }
        }
        album = album.or(release);
    }
    let duration = song["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"]
        .get("runs")
        .and_then(|runs| runs[0]["text"].as_str())
        .and_then(|duration| {
            duration.split(':').try_fold(0u32, |sum, part| {
                let seconds = part.parse::<u32>().ok()?;
                sum.checked_mul(60)?.checked_add(seconds)
            })
        });
    Some(json!({
        "id": id,
        "track": title,
        "artists": artists,
        "album": album,
        "duration": duration,
        "thumbnails": song["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
    }))
}

fn credits(value: &Value) -> (Vec<&str>, Option<&str>) {
    let mut artists = Vec::new();
    let mut album = None;
    for run in value["runs"].as_array().into_iter().flatten() {
        let page = &run["navigationEndpoint"]["browseEndpoint"];
        let kind = page
            .pointer(
                "/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType",
            )
            .and_then(Value::as_str);
        let Some(name) = run["text"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        match kind {
            Some("MUSIC_PAGE_TYPE_ARTIST") => artists.push(name),
            Some("MUSIC_PAGE_TYPE_ALBUM") => album = Some(name),
            _ => {}
        }
    }
    (artists, album)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::post};

    fn credit(name: &str, kind: &str) -> Value {
        json!({"text": name, "navigationEndpoint":{"browseEndpoint":{
            "browseEndpointContextSupportedConfigs":{"browseEndpointContextMusicConfig":{"pageType":kind}}
        }}})
    }

    fn song(number: u32) -> Value {
        let id = format!("{number:011}");
        let columns = [
            vec![json!({"text":format!("Music {number}")})],
            vec![
                credit("Singer", "MUSIC_PAGE_TYPE_ARTIST"),
                json!({"text":"100k plays"}),
            ],
            vec![credit("Release", "MUSIC_PAGE_TYPE_ALBUM")],
        ];
        json!({"musicResponsiveListItemRenderer":{
            "playlistItemData":{"videoId":id},
            "flexColumns":columns.map(|runs| json!({"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":runs}}})),
            "fixedColumns":[{"musicResponsiveListItemFixedColumnRenderer":{"text":{"runs":[{"text":"3:15"}]}}}],
            "thumbnail":{"musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":"https://yt3.googleusercontent.com/cover"}]}}}
        }})
    }

    #[tokio::test]
    async fn loads_the_artists_song_shelf_and_follows_playlist_continuation() {
        let id = "UC0000000000000000000000";
        let service = Router::new().route("/browse", post(move |Json(body): Json<Value>| async move {
            assert_eq!(body["context"]["client"]["clientName"], "WEB_REMIX");
            let payload = match body["browseId"].as_str() {
                Some(channel) if channel == id => json!({
                    "header":{"musicImmersiveHeaderRenderer":{"title":{"simpleText":"Artist"}}},
                    "contents":{"singleColumnBrowseResultsRenderer":{"tabs":[{"tabRenderer":{"content":{
                        "sectionListRenderer":{"contents":[{"musicShelfRenderer":{
                            "contents":[song(1)],
                            "bottomEndpoint":{"browseEndpoint":{"browseId":"VLfixture"}}
                        }}]}
                    }}}]}}
                }),
                Some("VLfixture") => {
                    let mut rows: Vec<_> = (1..=30).map(song).collect();
                    rows.push(json!({"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"next-token"}}}}));
                    json!({"contents":{"twoColumnBrowseResultsRenderer":{"secondaryContents":{"sectionListRenderer":{"contents":[
                        {"musicPlaylistShelfRenderer":{"contents":rows}}
                    ]}}}}})
                }
                None if body["continuation"] == "next-token" => json!({"onResponseReceivedActions":[
                    {"appendContinuationItemsAction":{"continuationItems":[song(30), song(31), song(32)]}}
                ]}),
                _ => panic!("unexpected Music browse request"),
            };
            Json(payload)
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = MusicMetadata::for_test(format!("http://{}/", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
        let first = client.artist_catalogue(id, 0, true).await.unwrap();
        assert_eq!(first.name, "Artist");
        assert_eq!(first.next_offset, Some(30));
        assert_eq!(first.tracks.len(), 30);
        assert!(first.tracks[0].music_metadata);
        assert!(first.tracks[0].music_title_available.unwrap());
        assert_eq!(first.tracks[0].artist.as_deref(), Some("Singer"));
        assert_eq!(first.tracks[0].album.as_deref(), Some("Release"));
        assert_eq!(first.tracks[0].duration, 195.);
        let next = client.artist_catalogue(id, 30, true).await.unwrap();
        assert_eq!(
            next.tracks
                .iter()
                .map(|track| track.title.as_str())
                .collect::<Vec<_>>(),
            ["Music 31", "Music 32"]
        );
        assert_eq!(next.previous_offset, Some(0));
        assert_eq!(next.next_offset, None);
        server.abort();
    }

    #[test]
    fn ignores_video_cards_outside_the_artist_video_shelf() {
        let shelf = |title, id| {
            json!({"musicCarouselShelfRenderer":{
                "header":{"musicCarouselShelfBasicHeaderRenderer":{"title":{"simpleText":title}}},
                "contents":[{"musicTwoRowItemRenderer":{
                    "title":{"simpleText":"Music video"},
                    "navigationEndpoint":{"watchEndpoint":{"videoId":id}}
                }}]
            }})
        };
        let sections = [
            shelf("Featured on", "abcdefghijk"),
            shelf("Videos", "12345678901"),
        ];
        let videos = preview_entries(&sections, None);
        assert_eq!(videos.len(), 1);
        assert_eq!(videos[0]["id"], "12345678901");
    }
}
