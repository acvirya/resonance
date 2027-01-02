use super::Result;
#[cfg(any(desktop, target_os = "android"))]
use super::drive;
use reqwest::Client;
use tauri::AppHandle;
use zeroize::Zeroizing;

pub(crate) struct Session {
    pub access: Zeroizing<String>,
    #[cfg(desktop)]
    refresh: Option<Zeroizing<String>>,
}

#[cfg(desktop)]
mod desktop {
    use super::super::drive::SCOPE;
    use super::*;
    use axum::{
        Router,
        extract::{Query, State},
        http::StatusCode,
        response::Html,
        routing::get,
    };
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use reqwest::Url;
    use ring::rand::{SecureRandom, SystemRandom};
    use serde::Deserialize;
    use sha2::{Digest, Sha256};
    use std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex},
        time::Duration,
    };
    use tauri::Manager;
    use tauri_plugin_opener::OpenerExt;
    use tokio::sync::oneshot;

    const CALLBACK: &str = "/oauth/google-drive";
    const CONSENT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
    const TOKEN: &str = "https://oauth2.googleapis.com/token";

    #[derive(Deserialize)]
    struct ClientFile {
        installed: Registration,
    }

    #[derive(Deserialize)]
    struct Registration {
        client_id: String,
        client_secret: String,
    }

    async fn registration(app: &AppHandle) -> Result<Registration> {
        if let Some(client) = bundled_registration(
            option_env!("RESONANCE_GOOGLE_OAUTH_CLIENT_ID"),
            option_env!("RESONANCE_GOOGLE_OAUTH_CLIENT_SECRET"),
        )? {
            return Ok(client);
        }
        let mut paths = Vec::<PathBuf>::new();
        if let Some(path) = std::env::var_os("RESONANCE_GOOGLE_OAUTH_CLIENT") {
            paths.push(path.into());
        }
        if let Ok(root) = app.path().app_config_dir() {
            paths.push(root.join("google-drive-client.json"));
        }
        #[cfg(debug_assertions)]
        if let Some(root) = std::env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(root).join("Resonance/oauth-pilot/desktop-client.json"));
        }
        for path in paths {
            match tokio::fs::metadata(&path).await {
                Ok(info) if info.is_file() && info.len() <= 32 * 1024 => {
                    let bytes =
                        Zeroizing::new(tokio::fs::read(&path).await.map_err(
                            |_| "Could not read the Google OAuth client configuration.",
                        )?);
                    let file: ClientFile = serde_json::from_slice(&bytes)
                        .map_err(|_| "Invalid Google Desktop OAuth client configuration.")?;
                    return validate(file.installed);
                }
                Ok(_) => return Err("Invalid Google OAuth client configuration file.".into()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    return Err("Could not read the Google OAuth client configuration.".into());
                }
            }
        }
        Err("This build has no Google Desktop OAuth client configured.".into())
    }

    fn bundled_registration(
        client_id: Option<&str>,
        client_secret: Option<&str>,
    ) -> Result<Option<Registration>> {
        let client_id = client_id.unwrap_or_default();
        let client_secret = client_secret.unwrap_or_default();
        if client_id.is_empty() && client_secret.is_empty() {
            return Ok(None);
        }
        validate(Registration {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
        })
        .map(Some)
    }

    fn validate(client: Registration) -> Result<Registration> {
        if client.client_id.ends_with(".apps.googleusercontent.com")
            && client.client_id.len() < 256
            && !client.client_secret.is_empty()
            && client.client_secret.len() < 512
        {
            Ok(client)
        } else {
            Err("Invalid Google Desktop OAuth client configuration.".into())
        }
    }

    fn random() -> Result<String> {
        let mut data = Zeroizing::new([0u8; 32]);
        SystemRandom::new()
            .fill(data.as_mut())
            .map_err(|_| "Could not create an authorization session.")?;
        Ok(URL_SAFE_NO_PAD.encode(data.as_ref()))
    }

    #[derive(Deserialize)]
    struct Callback {
        state: Option<String>,
        code: Option<String>,
        error: Option<String>,
    }
    type CallbackState = Arc<(String, Mutex<Option<oneshot::Sender<Callback>>>)>;

    async fn callback(
        State(state): State<CallbackState>,
        Query(result): Query<Callback>,
    ) -> (
        StatusCode,
        [(&'static str, &'static str); 2],
        Html<&'static str>,
    ) {
        let headers = [
            ("Cache-Control", "no-store"),
            ("Referrer-Policy", "no-referrer"),
        ];
        if result.state.as_deref() == Some(&state.0)
            && (result.code.is_some() || result.error.is_some())
            && let Ok(mut slot) = state.1.lock()
            && let Some(sender) = slot.take()
        {
            let _ = sender.send(result);
            return (
                StatusCode::OK,
                headers,
                Html(
                    "<!doctype html><title>Resonance</title><p>Return to Resonance to see your Google Drive connection.</p>",
                ),
            );
        }
        (
            StatusCode::BAD_REQUEST,
            headers,
            Html(
                "<!doctype html><title>Resonance</title><p>Invalid or expired connection request.</p>",
            ),
        )
    }

    #[cfg(test)]
    #[test]
    fn bundled_oauth_registration_distinguishes_empty_and_incomplete_settings() {
        let client_id = Some("resonance-test.apps.googleusercontent.com");
        assert!(bundled_registration(None, None).unwrap().is_none());
        assert!(bundled_registration(Some(""), Some("")).unwrap().is_none());
        assert!(bundled_registration(client_id, Some("")).is_err());
        assert!(bundled_registration(Some(""), Some("fixture-secret")).is_err());
        assert_eq!(
            bundled_registration(client_id, Some("fixture-secret"))
                .unwrap()
                .as_ref()
                .map(|registration| registration.client_id.as_str()),
            client_id
        );
    }

    #[cfg(test)]
    #[tokio::test]
    async fn oauth_callback_checks_state_and_accepts_only_one_response() {
        let (sender, receiver) = oneshot::channel();
        let state = Arc::new(("expected".into(), Mutex::new(Some(sender))));
        let attempt = |value: &str| Callback {
            state: Some(value.into()),
            code: Some("test-code".into()),
            error: None,
        };
        let response = callback(State(state.clone()), Query(attempt("unexpected"))).await;
        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let response = callback(State(state.clone()), Query(attempt("expected"))).await;
        assert_eq!(response.0, StatusCode::OK);
        assert_eq!(receiver.await.unwrap().code.as_deref(), Some("test-code"));
        let response = callback(State(state), Query(attempt("expected"))).await;
        assert_eq!(response.0, StatusCode::BAD_REQUEST);
    }

    #[derive(Deserialize)]
    struct Tokens {
        access_token: String,
        refresh_token: Option<String>,
        scope: Option<String>,
    }

    async fn exchange(
        client: &Client,
        registration: &Registration,
        fields: &[(&str, &str)],
    ) -> Result<Tokens> {
        let mut form = Url::parse(TOKEN).expect("Google token URL");
        form.query_pairs_mut()
            .extend_pairs(fields.iter().copied())
            .extend_pairs([
                ("client_id", registration.client_id.as_str()),
                ("client_secret", registration.client_secret.as_str()),
            ]);
        let response = drive::send(
            client
                .post(TOKEN)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(form.query().unwrap_or_default().to_owned()),
        )
        .await?;
        let status = response.status();
        let bytes = Zeroizing::new(drive::body(response, 64 * 1024).await?);
        if !status.is_success() {
            let rejected = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .is_some_and(|v| {
                    matches!(v["error"].as_str(), Some("invalid_grant" | "access_denied"))
                });
            return Err(if rejected {
                drive::REAUTHORIZE.into()
            } else {
                format!("Google authorization returned HTTP {}.", status.as_u16())
            });
        }
        let tokens: Tokens = serde_json::from_slice(&bytes)
            .map_err(|_| "Google returned an invalid authorization response.")?;
        if tokens.access_token.is_empty()
            || tokens
                .scope
                .as_ref()
                .is_some_and(|scope| !scope.split_whitespace().any(|s| s == SCOPE))
        {
            return Err("Google did not grant access to the Resonance app data folder.".into());
        }
        Ok(tokens)
    }

    fn keyring(root: &Path) -> Result<keyring::Entry> {
        let profile =
            crate::profile::credential_namespace(root).map_err(crate::persistence::err)?;
        keyring::Entry::new(&format!("com.virya.resonance.drive.{profile}"), "sync")
            .map_err(|_| "The system credential store is unavailable.".into())
    }

    pub(crate) async fn persist(root: PathBuf, session: Session) -> Result<Zeroizing<String>> {
        if let Some(refresh) = session.refresh {
            tokio::task::spawn_blocking(move || {
                keyring(&root)?.set_password(refresh.as_str()).map_err(|_| {
                    "Could not save Google authorization in the system credential store.".to_owned()
                })
            })
            .await
            .map_err(|_| "The system credential store did not respond.")??;
        }
        Ok(session.access)
    }

    pub(crate) async fn remove(root: PathBuf) -> Result<()> {
        tokio::task::spawn_blocking(move || match keyring(&root)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(
                "Could not remove Google authorization from the system credential store.".into(),
            ),
        })
        .await
        .map_err(|_| "The system credential store did not respond.")?
    }

    pub(crate) async fn authorize(
        app: &AppHandle,
        client: &Client,
        root: PathBuf,
        interactive: bool,
    ) -> Result<Session> {
        let registration = registration(app).await?;
        let tokens = if interactive {
            let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .await
                .map_err(|_| "Could not open the Google authorization callback.")?;
            let port = listener
                .local_addr()
                .map_err(|_| "Could not determine the authorization callback port.")?
                .port();
            let redirect = format!("http://127.0.0.1:{port}{CALLBACK}");
            let state = random()?;
            let verifier = Zeroizing::new(random()?);
            let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
            let mut url = Url::parse(CONSENT).expect("Google consent URL");
            url.query_pairs_mut().extend_pairs([
                ("client_id", registration.client_id.as_str()),
                ("redirect_uri", &redirect),
                ("response_type", "code"),
                ("scope", SCOPE),
                ("state", &state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("access_type", "offline"),
                ("prompt", "consent select_account"),
            ]);
            let (send, receive) = oneshot::channel();
            let router = Router::new()
                .route(CALLBACK, get(callback))
                .with_state(Arc::new((state, Mutex::new(Some(send)))));
            let (stop, stopped) = oneshot::channel();
            let server = axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .into_future();
            tokio::pin!(server);
            app.opener()
                .open_url(url.as_str(), None::<&str>)
                .map_err(|_| "Could not open the system browser.")?;
            let outcome = tokio::select! {
                outcome = tokio::time::timeout(Duration::from_secs(180), receive) => outcome,
                _ = &mut server => return Err("The Google authorization callback closed.".into()),
            };
            let _ = stop.send(());
            let _ = tokio::time::timeout(Duration::from_millis(500), &mut server).await;
            let result = outcome
                .map_err(|_| "Google authorization timed out.")?
                .map_err(|_| "Google authorization was interrupted.")?;
            if result.error.is_some() {
                return Err("Google Drive authorization was declined.".into());
            }
            let code = Zeroizing::new(
                result
                    .code
                    .filter(|c| !c.is_empty())
                    .ok_or("Google did not return an authorization code.")?,
            );
            let _slot = crate::tasks::other(app, "google.authorize").await;
            let tokens = exchange(
                client,
                &registration,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code.as_str()),
                    ("redirect_uri", &redirect),
                    ("code_verifier", verifier.as_str()),
                ],
            )
            .await?;
            if tokens.refresh_token.as_deref().is_none_or(str::is_empty) {
                return Err("Google did not return persistent authorization. Reconnect and grant Drive access.".into());
            }
            tokens
        } else {
            let refresh = tokio::task::spawn_blocking(move || {
                keyring(&root)?
                    .get_password()
                    .map(Zeroizing::new)
                    .map_err(|error| match error {
                        keyring::Error::NoEntry => drive::REAUTHORIZE.to_string(),
                        _ => {
                            "Could not read Google authorization from the system credential store."
                                .into()
                        }
                    })
            })
            .await
            .map_err(|_| "The system credential store did not respond.")??;
            let _slot = crate::tasks::other(app, "google.refresh").await;
            exchange(
                client,
                &registration,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh.as_str()),
                ],
            )
            .await?
        };
        Ok(Session {
            access: Zeroizing::new(tokens.access_token),
            refresh: tokens.refresh_token.map(Zeroizing::new),
        })
    }
}

#[cfg(target_os = "android")]
pub(crate) fn android_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("catalogue-sync-native")
        .setup(|app, api| {
            use tauri::Manager;
            let handle =
                api.register_android_plugin("com.virya.tauri_app", "CatalogueSyncPlugin")?;
            app.manage(AndroidAuth(handle));
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
struct AndroidAuth(tauri::plugin::PluginHandle<tauri::Wry>);

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use std::path::PathBuf;
    use tauri::Manager;

    #[derive(serde::Deserialize)]
    struct Authorization {
        token: Option<String>,
        status: Option<String>,
    }

    pub(crate) async fn authorize(
        app: &AppHandle,
        _: &Client,
        _: PathBuf,
        interactive: bool,
    ) -> Result<Session> {
        let _slot = crate::tasks::other(app, "google.authorize").await;
        let auth = app.state::<AndroidAuth>();
        let response: Authorization = tokio::time::timeout(
            std::time::Duration::from_secs(if interactive { 180 } else { 20 }),
            auth.0.run_mobile_plugin_async(
                "authorize",
                serde_json::json!({"interactive":interactive}),
            ),
        )
        .await
        .map_err(|_| "Google authorization timed out.")?
        .map_err(|_| "Could not start Google Play Services authorization.")?;
        if let Some(token) = response.token.filter(|token| !token.is_empty()) {
            Ok(Session {
                access: Zeroizing::new(token),
            })
        } else {
            Err(match response.status.as_deref() {
                Some("consent") => drive::REAUTHORIZE.into(),
                Some("cancelled") => "Google Drive authorization was declined.".into(),
                Some("network") => {
                    "Google Play Services could not connect. Sync will retry.".into()
                }
                _ => "Google Play Services could not authorize Google Drive.".into(),
            })
        }
    }

    pub(crate) async fn persist(_: PathBuf, session: Session) -> Result<Zeroizing<String>> {
        Ok(session.access)
    }

    pub(crate) async fn remove(_: PathBuf) -> Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "android")]
pub(crate) use android::{authorize, persist, remove};
#[cfg(desktop)]
pub(crate) use desktop::{authorize, persist, remove};

#[cfg(not(any(desktop, target_os = "android")))]
mod unavailable {
    use super::*;
    use std::path::PathBuf;

    pub(crate) async fn authorize(
        _: &AppHandle,
        _: &Client,
        _: PathBuf,
        _: bool,
    ) -> Result<Session> {
        Err("Google Drive catalogue sync is unavailable on this platform.".into())
    }
    pub(crate) async fn persist(_: PathBuf, session: Session) -> Result<Zeroizing<String>> {
        Ok(session.access)
    }
    pub(crate) async fn remove(_: PathBuf) -> Result<()> {
        Ok(())
    }
}
#[cfg(not(any(desktop, target_os = "android")))]
pub(crate) use unavailable::{authorize, persist, remove};
