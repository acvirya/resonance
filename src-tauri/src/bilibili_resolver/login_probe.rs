//! Interactive Windows-only probe. The main app never creates this browser or shares its state.
use super::{BilibiliResolver, StreamOrigin, in_domain, is_default_https, link_video_id};
use crate::{playback::proxy::StreamProxy, youtube_resolver::Tools};
use reqwest::Url;
use std::{collections::BTreeMap, io::Write, sync::Mutex, time::Duration};
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    http::{Response, StatusCode},
    webview::{Cookie, NewWindowResponse},
};
use tempfile::TempPath;

const LOGIN: &str = "https://passport.bilibili.com/login";
const PLAYER_PAGE: &str = "bilibili-probe://localhost/player";
const VIDEO: &str = "https://www.bilibili.com/video/BV1b4KPeYE5J/";

#[derive(Default)]
struct PlaybackProbe(Mutex<Option<String>>);

pub fn run() {
    let video = std::env::args().nth(1).unwrap_or_else(|| VIDEO.into());
    let id = match link_video_id(&video) {
        Ok(Some(id)) => id,
        _ => {
            eprintln!("Expected a direct HTTPS Bilibili video URL.");
            std::process::exit(2);
        }
    };
    let profile = tempfile::Builder::new()
        .prefix("resonance-bilibili-webview-")
        .tempdir()
        .expect("Could not create an isolated WebView2 profile");
    let directory = profile.path().to_path_buf();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default()
        .manage(PlaybackProbe::default())
        .register_uri_scheme_protocol("bilibili-probe", |ctx, request| {
            if ctx.webview_label() != "bilibili-probe-player" {
                return response(StatusCode::NOT_FOUND, "");
            }
            match (request.method().as_str(), request.uri().path()) {
                ("GET", "/player") => {
                    let state = ctx.app_handle().state::<PlaybackProbe>();
                    let url = state.0.lock().ok().and_then(|url| url.clone());
                    match url {
                        Some(url) => response(StatusCode::OK, &player_html(&url)),
                        None => response(StatusCode::NOT_FOUND, ""),
                    }
                }
                ("POST", "/played") => {
                    eprintln!("PLAYBACK_VERIFIED: WebView2 advanced the audio playback position.");
                    response(StatusCode::NO_CONTENT, "")
                }
                ("POST", "/media-error") => {
                    eprintln!("PROBE_FAILED: WebView2 could not play the resolved audio stream.");
                    response(StatusCode::NO_CONTENT, "")
                }
                _ => response(StatusCode::NOT_FOUND, ""),
            }
        })
        .setup(move |app| {
            let login = WebviewWindowBuilder::new(app, "bilibili-probe-login", external(LOGIN))
                .title("Resonance - Bilibili login probe")
                .inner_size(900.0, 760.0)
                .data_directory(directory.clone())
                .incognito(true)
                .devtools(false)
                .on_navigation(|url| {
                    is_default_https(url)
                        && url
                            .host_str()
                            .is_some_and(|host| in_domain(host, "bilibili.com"))
                })
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_download(|_, _| false)
                .build()?;
            eprintln!("WAITING_FOR_LOGIN: Sign in on the official Bilibili page.");
            let app = app.handle().clone();
            let directory = directory.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = verify(&app, &login, &id, directory).await {
                    eprintln!("PROBE_FAILED: {error}");
                    app.exit(1);
                }
            });
            Ok(())
        })
        .build(context)
        .expect("Could not build the WebView2 probe");
    let exit_code = app.run_return(|_, _| {});
    drop(profile);
    std::process::exit(exit_code);
}

fn external(url: &str) -> WebviewUrl {
    WebviewUrl::External(Url::parse(url).expect("valid probe URL"))
}

async fn verify(
    app: &AppHandle,
    login: &WebviewWindow,
    id: &str,
    directory: std::path::PathBuf,
) -> Result<(), String> {
    let jar = wait_for_login(login, id, &directory).await?;
    eprintln!("SESSION_DETECTED: WebView2 has a Bilibili login cookie. Testing yt-dlp.");
    let resolver = BilibiliResolver::new(Tools::default().yt_dlp);
    let session_args = ["--cookies".to_owned(), jar.to_string_lossy().into_owned()];
    let result = resolver.extract_with_args(id, &session_args).await;
    drop(jar);
    let stream = StreamOrigin::Bilibili.parse(&result?)?;
    let url = StreamProxy::start()?.register_bilibili(stream)?;
    eprintln!("STREAM_RESOLVED: yt-dlp returned a Bilibili audio stream.");
    *app.state::<PlaybackProbe>()
        .0
        .lock()
        .map_err(|_| "Could not prepare the preview")? = Some(url);
    let player = WebviewUrl::CustomProtocol(Url::parse(PLAYER_PAGE).expect("valid preview URL"));
    WebviewWindowBuilder::new(app, "bilibili-probe-player", player)
        .title("Resonance - Bilibili audio probe")
        .inner_size(520.0, 250.0)
        .data_directory(directory)
        .incognito(true)
        .devtools(false)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .build()
        .map_err(|_| "Could not open the WebView2 audio preview")?;
    login
        .destroy()
        .map_err(|_| "Could not close the Bilibili login window")?;
    Ok(())
}

async fn wait_for_login(
    login: &WebviewWindow,
    id: &str,
    directory: &std::path::Path,
) -> Result<TempPath, String> {
    let urls = [
        format!("https://www.bilibili.com/video/{id}/")
            .parse::<Url>()
            .unwrap(),
        Url::parse("https://api.bilibili.com/x/web-interface/nav").unwrap(),
        Url::parse("https://api.bilibili.com/x/player/wbi/playurl").unwrap(),
    ];
    for _ in 0..300 {
        let mut cookies = Vec::new();
        for url in &urls {
            cookies.extend(
                login
                    .cookies_for_url(url.clone())
                    .map_err(|_| "Could not read the isolated WebView2 session")?,
            );
        }
        if let Some(contents) = cookie_jar(&cookies) {
            let mut file = tempfile::Builder::new()
                .prefix("resonance-bilibili-cookies-")
                .tempfile_in(directory)
                .map_err(|_| "Could not create the temporary Bilibili cookie file")?;
            file.write_all(contents.as_bytes())
                .map_err(|_| "Could not write the temporary Bilibili cookie file")?;
            return Ok(file.into_temp_path());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err("No authenticated Bilibili session was detected within five minutes.".into())
}

fn cookie_jar(cookies: &[Cookie<'_>]) -> Option<String> {
    let mut accepted = BTreeMap::new();
    for cookie in cookies {
        // WebView2 is queried on subdomains, so any apex cookie returned here
        // already applies to subdomains. The cookie crate strips the leading dot.
        let domain = match cookie.domain() {
            Some("bilibili.com") => ".bilibili.com",
            Some(domain @ ("www.bilibili.com" | "api.bilibili.com")) => domain,
            _ => continue,
        };
        let path = cookie.path().unwrap_or("/");
        if !path.starts_with('/')
            || [cookie.name(), cookie.value(), path]
                .iter()
                .any(|value| value.chars().any(char::is_control))
        {
            continue;
        }
        accepted.insert((domain, path, cookie.name()), cookie);
    }
    if !accepted.iter().any(|((domain, path, name), cookie)| {
        matches!(*domain, ".bilibili.com" | "api.bilibili.com")
            && *path == "/"
            && *name == "SESSDATA"
            && !cookie.value().is_empty()
    }) {
        return None;
    }
    let mut contents = "# Netscape HTTP Cookie File\r\n".to_owned();
    for ((domain, path, name), cookie) in accepted {
        let subdomains = if domain.starts_with('.') {
            "TRUE"
        } else {
            "FALSE"
        };
        let secure = if cookie.secure() == Some(true) {
            "TRUE"
        } else {
            "FALSE"
        };
        let expires = cookie
            .expires_datetime()
            .map_or(0, |date| date.unix_timestamp());
        contents.push_str(&format!(
            "{domain}\t{subdomains}\t{path}\t{secure}\t{expires}\t{name}\t{}\r\n",
            cookie.value()
        ));
    }
    Some(contents)
}

fn response(status: StatusCode, body: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("content-type", "text/html; charset=utf-8")
        .body(body.as_bytes().to_vec())
        .expect("valid probe response")
}

fn player_html(url: &str) -> String {
    format!(
        r#"<!doctype html><meta charset="utf-8"><title>Bilibili audio probe</title>
<h1>Bilibili audio probe</h1><p id="status">Press Play if audio does not start automatically.</p>
<audio controls autoplay src="{url}"></audio>
<script>
const audio = document.querySelector('audio');
const status = document.querySelector('#status');
function verify() {{
  if (audio.currentTime < 0.5 || audio.paused) return;
  audio.removeEventListener('timeupdate', verify);
  fetch('/played', {{ method: 'POST' }});
  status.textContent = 'Playback verified.';
}}
audio.addEventListener('timeupdate', verify);
audio.addEventListener('error', () => {{
  fetch('/media-error', {{ method: 'POST' }});
  status.textContent = 'WebView2 could not play the stream.';
}});
</script>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_only_bilibili_cookies_and_requires_a_login_session() {
        let invalid = [
            Cookie::build(("SESSDATA", "fake"))
                .domain("bilibili.com.example.org")
                .build(),
            Cookie::build(("SESSDATA", "fake"))
                .domain("www.bilibili.com")
                .build(),
            Cookie::build(("SESSDATA", ""))
                .domain(".bilibili.com")
                .build(),
            Cookie::build(("SESSDATA", "invalid\tvalue"))
                .domain(".bilibili.com")
                .build(),
        ];
        assert!(cookie_jar(&invalid).is_none());
        let session = Cookie::build(("SESSDATA", "test-value"))
            .domain(".bilibili.com")
            .path("/")
            .secure(true)
            .http_only(true)
            .build();
        let jar = cookie_jar(&[invalid[0].clone(), session.clone(), session]).unwrap();
        assert_eq!(
            jar,
            "# Netscape HTTP Cookie File\r\n.bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\ttest-value\r\n"
        );
    }
}
