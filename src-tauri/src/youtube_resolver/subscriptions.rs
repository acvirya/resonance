use super::{YoutubeResolver, artists::valid_channel_id, parse_youtube_entries};
use crate::models::Track;
use serde_json::Value;

pub(crate) struct ChannelUpload {
    pub track: Track,
    pub published_at: i64,
}

pub(crate) struct ChannelNews {
    pub uploads: Vec<ChannelUpload>,
    pub avatar_url: Option<String>,
    pub avatar: Option<Vec<u8>>,
}

impl YoutubeResolver {
    pub(crate) async fn channel_news(
        &self,
        channel_id: &str,
        cutoff: i64,
        previous_url: Option<&str>,
    ) -> Result<ChannelNews, String> {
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
        let mut news = parse_news(&output)?;
        // Photos are optional, including on channels without a Videos tab.
        if let Some(url) = news.avatar_url.as_deref().or(previous_url) {
            news.avatar = crate::artwork::fetch_avatar(url).await.ok();
        }
        Ok(news)
    }
}

fn parse_news(output: &str) -> Result<ChannelNews, String> {
    let response: Value = serde_json::from_str(output).map_err(|error| error.to_string())?;
    let entries = response["entries"]
        .as_array()
        .ok_or("Missing channel uploads")?;
    let uploads = entries
        .iter()
        .filter_map(|entry| {
            Some(ChannelUpload {
                published_at: entry["published_at"].as_i64()?,
                track: parse_youtube_entries(std::slice::from_ref(entry), false, 1).pop()?,
            })
        })
        .collect();
    Ok(ChannelNews {
        uploads,
        avatar_url: response["avatar_url"]
            .as_str()
            .and_then(crate::artwork::avatar_url)
            .map(str::to_owned),
        avatar: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_dated_valid_videos() {
        let uploads = parse_news(
            r#"{"entries":[
          {"id":"abcdefghijk","title":"New music","published_at":1234,"duration":81},
          {"id":"2bcdefghijk","title":"Without date"},
          {"id":"invalid","title":"Invalid ID","published_at":4567},
          {"id":"3bcdefghijk","title":"[Private video]","published_at":4321}
        ]}"#,
        )
        .unwrap()
        .uploads;
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].published_at, 1234);
        assert_eq!(uploads[0].track.duration, 81.0);
        assert!(uploads[0].track.artist.is_none());
        assert!(parse_news("{}").is_err());
    }

    #[test]
    fn accepts_avatars_without_uploads_and_ignores_missing_or_invalid_urls() {
        let news =
            parse_news(r#"{"entries":[],"avatar_url":"https://yt3.ggpht.com/artist"}"#).unwrap();
        assert!(news.uploads.is_empty());
        assert_eq!(
            news.avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/artist")
        );
        for response in [
            r#"{"entries":[]}"#,
            r#"{"entries":[],"avatar_url":"https://yt3.ggpht.com.example.org/artist"}"#,
            r#"{"entries":[],"avatar_url":"file:///avatar.png"}"#,
        ] {
            assert!(parse_news(response).unwrap().avatar_url.is_none());
        }
    }

    #[tokio::test]
    #[ignore = "requires prepared bundle and access to YouTube"]
    async fn downloads_an_avatar_from_a_real_subscription_check() {
        let resolver = YoutubeResolver::new(super::super::Tools::default());
        let news = resolver
            .channel_news(
                "UCln9P4Qm3-EAY4aiEPmRwEA",
                chrono::Utc::now().timestamp_millis(),
                None,
            )
            .await
            .unwrap();
        assert!(crate::artwork::avatar_mime(&news.avatar.unwrap()).is_some());
    }
}
