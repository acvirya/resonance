use super::{Result, err};
use semver::Version;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Feed {
    version: String,
}

fn newer_beta(current: &Version, bytes: &[u8]) -> Result<Option<Version>> {
    let feed: Feed = serde_json::from_slice(bytes).map_err(err)?;
    let version = Version::parse(&feed.version).map_err(err)?;
    let number = version.pre.as_str().strip_prefix("beta.");
    if number
        .and_then(|n| n.parse::<u32>().ok())
        .is_none_or(|n| n == 0)
        || !version.build.is_empty()
    {
        return Err("Invalid Android beta version".into());
    }
    Ok((version > *current).then_some(version))
}

#[cfg(target_os = "android")]
pub(super) async fn fetch(
    app: &tauri::AppHandle,
    rollback: bool,
) -> Result<Option<super::Pending>> {
    if rollback {
        return Err("Rollback is unavailable on Android".into());
    }
    let mut response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(err)?
        .get("https://resonance.heartbell.my.id/beta/android.json")
        .send()
        .await
        .map_err(err)?;
    if !response.status().is_success() {
        return Err("Could not check for Android updates".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(err)? {
        if chunk.len() > 1024 - bytes.len() {
            return Err("Android update response is too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(
        newer_beta(&app.package_info().version, &bytes)?.map(|version| super::Pending {
            offer: super::Offer {
                id: uuid::Uuid::new_v4().to_string(),
                version: version.to_string(),
                notes: String::new(),
                rollback: false,
            },
        }),
    )
}

#[cfg(target_os = "android")]
#[tauri::command]
pub fn open_android_release(
    app: tauri::AppHandle,
    state: tauri::State<'_, super::Updates>,
    offer_id: String,
) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    let version = state
        .pending
        .lock()
        .map_err(err)?
        .as_ref()
        .filter(|pending| pending.offer.id == offer_id)
        .map(|pending| pending.offer.version.clone())
        .ok_or("Check for updates again to open the current release.")?;
    app.opener()
        .open_url(
            format!("https://github.com/acvirya/resonance/releases/tag/v{version}"),
            None::<&str>,
        )
        .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_order_is_numeric_and_only_newer_releases_are_offered() {
        let current = Version::parse("0.1.2-beta.9").unwrap();
        for (value, expected) in [
            ("0.1.2-beta.8", false),
            ("0.1.2-beta.9", false),
            ("0.1.2-beta.10", true),
            ("0.1.3-beta.1", true),
        ] {
            let feed = serde_json::json!({"version": value});
            assert_eq!(
                newer_beta(&current, feed.to_string().as_bytes())
                    .unwrap()
                    .is_some(),
                expected
            );
        }
    }

    #[test]
    fn rejects_malformed_or_off_channel_versions_and_external_urls() {
        let current = Version::parse("0.1.2-beta.3").unwrap();
        for feed in [
            r#"{"version":"0.1.2-beta.4","url":"https://example.com"}"#,
            r#"{"version":"0.1.2-beta.4/other"}"#,
            r#"{"version":"0.1.3"}"#,
            r#"{"version":"0.1.3-rc.1"}"#,
            r#"{"version":"0.1.3-beta.0"}"#,
        ] {
            assert!(newer_beta(&current, feed.as_bytes()).is_err());
        }
    }
}
