//! Bounded cover sidecar transfers. Audio bytes are never rewritten.
use std::time::Duration;

fn allowed_artwork_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| {
            host == "ytimg.com"
                || host.ends_with(".ytimg.com")
                || host == "googleusercontent.com"
                || host.ends_with(".googleusercontent.com")
                || host == "lh3.google.com"
        })
}

/// Bounded image transfer with redirect validation. Accept portable JPEG/PNG sidecars.
pub async fn fetch_artwork(url: &str) -> Result<Vec<u8>, String> {
    let url = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
    if !allowed_artwork_url(&url) {
        return Err("URL cover tidak valid".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 3 && allowed_artwork_url(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("Redirect cover tidak valid")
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
        if bytes.len() + chunk.len() > 5 * 1024 * 1024 {
            return Err("Cover melebihi 5 MB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let picture = lofty::picture::Picture::from_reader(&mut std::io::Cursor::new(&bytes))
        .map_err(|e| e.to_string())?;
    if !matches!(
        picture.mime_type(),
        Some(lofty::picture::MimeType::Jpeg | lofty::picture::MimeType::Png)
    ) {
        return Err("Format cover tidak didukung".into());
    }
    Ok(bytes)
}
