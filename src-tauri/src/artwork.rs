//! Bounded artwork transfers for downloaded audio and subscription avatars.
use std::time::Duration;

#[derive(Clone, Copy)]
enum Kind {
    Cover,
    Avatar,
}

fn allowed_url(url: &reqwest::Url, kind: Kind) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| {
            host.ends_with(".ytimg.com")
                || host.ends_with(".googleusercontent.com")
                || match kind {
                    Kind::Avatar => host == "yt3.ggpht.com",
                    Kind::Cover => matches!(
                        host,
                        "ytimg.com" | "googleusercontent.com" | "lh3.google.com"
                    ),
                }
        })
}

pub(crate) fn avatar_url(value: &str) -> Option<&str> {
    (value.len() <= 2048 && allowed_url(&reqwest::Url::parse(value).ok()?, Kind::Avatar))
        .then_some(value)
}

pub(crate) async fn fetch_cover(url: &str) -> Result<Vec<u8>, String> {
    fetch(url, Kind::Cover, 5 * 1024 * 1024).await
}

pub(crate) async fn fetch_avatar(url: &str) -> Result<Vec<u8>, String> {
    let bytes = fetch(url, Kind::Avatar, 256 * 1024).await?;
    // Avoid replacing a usable photo with a truncated CDN response.
    if avatar_mime(&bytes).is_none() {
        return Err("Incomplete channel avatar".into());
    }
    Ok(bytes)
}

pub(crate) fn avatar_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.ends_with(b"IEND\xaeB\x60\x82") {
        Some("image/png")
    } else {
        None
    }
}

async fn fetch(url: &str, kind: Kind, limit: usize) -> Result<Vec<u8>, String> {
    let url = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
    if !allowed_url(&url, kind) {
        return Err("Invalid artwork URL".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() < 3 && allowed_url(attempt.url(), kind) {
                attempt.follow()
            } else {
                attempt.error("Invalid artwork redirect")
            }
        }))
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(url)
        .header("Accept", "image/jpeg,image/png")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > limit {
            return Err("Artwork exceeds the size limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let picture = lofty::picture::Picture::from_reader(&mut std::io::Cursor::new(&bytes))
        .map_err(|e| e.to_string())?;
    if !matches!(
        picture.mime_type(),
        Some(lofty::picture::MimeType::Jpeg | lofty::picture::MimeType::Png)
    ) {
        return Err("Unsupported artwork format".into());
    }
    Ok(bytes)
}
