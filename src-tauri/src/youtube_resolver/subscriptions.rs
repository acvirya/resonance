use super::{YoutubeResolver, artists::valid_channel_id, parse_youtube_entries};
use crate::models::Track;
use serde_json::Value;

pub(crate) struct ChannelUpload {
    pub track: Track,
    pub published_at: i64,
}

impl YoutubeResolver {
    pub(crate) async fn channel_uploads(
        &self,
        channel_id: &str,
        cutoff: i64,
    ) -> Result<Vec<ChannelUpload>, String> {
        if !valid_channel_id(channel_id) {
            return Err("Invalid YouTube channel ID".into());
        }
        let _permit = self
            .youtube(
                "youtube.subscriptions",
                super::scheduler::Priority::Automatic,
            )
            .await;
        let output = self
            .bridge("channel-news", &[channel_id, &cutoff.to_string()])
            .await?;
        parse_uploads(&output)
    }
}

fn parse_uploads(output: &str) -> Result<Vec<ChannelUpload>, String> {
    let response: Value = serde_json::from_str(output).map_err(|error| error.to_string())?;
    let entries = response["entries"]
        .as_array()
        .ok_or("Missing channel uploads")?;
    Ok(entries
        .iter()
        .filter_map(|entry| {
            Some(ChannelUpload {
                published_at: entry["published_at"].as_i64()?,
                track: parse_youtube_entries(std::slice::from_ref(entry), false, 1).pop()?,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_dated_valid_videos() {
        let uploads = parse_uploads(
            r#"{"entries":[
          {"id":"abcdefghijk","title":"New music","published_at":1234,"duration":81},
          {"id":"2bcdefghijk","title":"Without date"},
          {"id":"invalid","title":"Invalid ID","published_at":4567},
          {"id":"3bcdefghijk","title":"[Private video]","published_at":4321}
        ]}"#,
        )
        .unwrap();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].published_at, 1234);
        assert_eq!(uploads[0].track.duration, 81.0);
        assert!(uploads[0].track.artist.is_none());
        assert!(parse_uploads("{}").is_err());
    }
}
