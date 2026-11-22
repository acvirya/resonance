use reqwest::{Url, redirect::Policy};
use serde_json::Value;
use std::collections::HashMap;

pub struct StreamInfo {
    pub url: String,
    pub headers: HashMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamOrigin {
    Youtube,
    Bilibili,
}

pub(crate) fn is_default_https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

pub(crate) fn in_domain(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

impl StreamOrigin {
    pub(crate) fn validate_url(self, url: &str) -> Result<(), String> {
        let url = Url::parse(url).map_err(|error| error.to_string())?;
        let allowed = url.host_str().is_some_and(|host| match self {
            Self::Youtube => host.ends_with(".googlevideo.com"),
            Self::Bilibili => in_domain(host, "bilivideo.com") || in_domain(host, "bilivideo.cn"),
        });
        if is_default_https(&url) && allowed {
            Ok(())
        } else {
            Err(match self {
                Self::Youtube => "Invalid YouTube stream host",
                Self::Bilibili => "Invalid Bilibili stream host",
            }
            .into())
        }
    }

    pub(crate) fn redirect_policy(self) -> Policy {
        Policy::custom(move |attempt| {
            if attempt.previous().len() > 3 {
                attempt.error("Too many audio redirects")
            } else if let Err(error) = self.validate_url(attempt.url().as_str()) {
                attempt.error(error)
            } else {
                attempt.follow()
            }
        })
    }

    pub(crate) fn parse(self, value: &Value) -> Result<StreamInfo, String> {
        let url = value["url"]
            .as_str()
            .ok_or("No audio stream is available")?
            .to_owned();
        self.validate_url(&url)?;
        let mut headers = HashMap::new();
        for name in ["User-Agent", "Referer", "Origin", "Accept-Language"] {
            if let Some(value) = value["http_headers"][name].as_str() {
                if value.contains(['\r', '\n']) {
                    return Err("Invalid audio stream header".into());
                }
                headers.insert(name.into(), value.into());
            }
        }
        Ok(StreamInfo { url, headers })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilibili_streams_only_accept_https_bilibili_cdn_hosts() {
        for url in [
            "https://cdn.bilivideo.com/media",
            "https://cdn.bilivideo.cn/media",
        ] {
            assert!(StreamOrigin::Bilibili.validate_url(url).is_ok());
            assert!(StreamOrigin::Youtube.validate_url(url).is_err());
        }
        for url in [
            "https://cdn.bilivideo.com.example.org/media",
            "https://fakebilivideo.cn/media",
            "https://cdn.bilivideo.com:8080/media",
            "https://user@cdn.bilivideo.com/media",
            "http://cdn.bilivideo.com/media",
            "https://audio.googlevideo.com/media",
            "https://127.0.0.1/media",
        ] {
            assert!(StreamOrigin::Bilibili.validate_url(url).is_err(), "{url}");
        }
    }
}
