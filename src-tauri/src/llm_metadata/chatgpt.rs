use super::{
    Failure, Result,
    credentials::{self, ProviderKey},
    err,
};
use axum::{
    Router,
    extract::{Query, State},
    http::StatusCode,
    response::Html,
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use reqwest::{Client, Url};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
    signature,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    future::IntoFuture,
    io::Write,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Mutex as AsyncMutex, oneshot},
};
use zeroize::Zeroizing;

const ISSUER: &str = "https://auth.openai.com";
const RESOURCE: &str = "https://api.openai.com/v1";
const PERMISSION: &str = "chatgpt.tokens.use.direct";
const SCOPE: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const DYNAMIC: &str = "dynamic_agent_client";
const CALLBACK: &str = "/auth/callback";
const VAULT: &str = "metadata-chatgpt.session";
const AAD: &[u8] = b"Resonance ChatGPT session v1";

fn now_seconds() -> i64 {
    crate::persistence::now() / 1000
}

#[derive(Clone)]
pub(super) struct ChatGpt {
    client: Client,
    session: Arc<AsyncMutex<()>>,
    sign_in: Arc<AsyncMutex<()>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Vault {
    host: String,
    client_id: Option<String>,
    subject: Option<String>,
    email: Option<String>,
    tokens: Option<Tokens>,
    #[serde(default)]
    welcomed: bool,
    #[serde(default)]
    needs_consent: bool,
}

#[derive(Serialize, Deserialize)]
struct Tokens {
    access: String,
    refresh: String,
    id_token: String,
    scope: String,
    expires_at: i64,
}

impl Drop for Tokens {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.access.zeroize();
        self.refresh.zeroize();
        self.id_token.zeroize();
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    scope: Option<String>,
    expires_in: i64,
    token_type: String,
}

struct ExchangeError {
    failure: Failure,
    invalid_session: bool,
}

impl From<Failure> for ExchangeError {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            invalid_session: false,
        }
    }
}

#[derive(Deserialize)]
struct Identity {
    iss: String,
    aud: Value,
    sub: String,
    email: Option<String>,
    nonce: Option<String>,
    exp: i64,
    nbf: Option<i64>,
    azp: Option<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    pub(super) connected: bool,
    email: Option<String>,
}

#[derive(Deserialize)]
struct Callback {
    state: Option<String>,
    code: Option<String>,
    client_id: Option<String>,
    error: Option<String>,
}

type CallbackState = Arc<(String, Mutex<Option<oneshot::Sender<Callback>>>)>;

impl ChatGpt {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(err)?,
            session: Arc::default(),
            sign_in: Arc::default(),
        })
    }

    pub(super) fn status(root: &Path) -> Result<Status> {
        let vault = read(root)?;
        Ok(Status {
            connected: vault.tokens.is_some(),
            email: vault.email.filter(|_| vault.tokens.is_some()),
        })
    }

    pub(super) async fn connect(
        &self,
        root: &Path,
        tasks: &crate::tasks::Tasks,
        open: impl FnOnce(&Url) -> Result<()> + Send,
    ) -> Result<bool> {
        let _sign_in = self
            .sign_in
            .try_lock()
            .map_err(|_| "A ChatGPT sign-in is already open")?;
        let mut vault = {
            let _session = self.session.lock().await;
            let mut vault = read(root)?;
            if vault.host.is_empty() {
                vault.host = format!("urn:uuid:{}", uuid::Uuid::new_v4());
                write(root, &vault)?;
            }
            vault
        };
        let (code, client_id, attempt) = authorize(&vault, open).await?;
        let _slot = tasks.other("openai.authorize", None).await;
        let _session = self.session.lock().await;
        vault = read(root)?;
        if vault.client_id.is_none() {
            vault.client_id = Some(client_id.clone());
            write(root, &vault)?;
        }
        let tokens = self
            .exchange(&[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("code_verifier", &attempt.verifier),
                ("redirect_uri", &attempt.redirect),
                ("resource", RESOURCE),
            ])
            .await
            .map_err(|error| error.failure.message)?;
        let id_token = tokens
            .id_token
            .as_deref()
            .ok_or("ChatGPT did not return account identity")?;
        let identity = self
            .identity(id_token, &client_id, Some(&attempt.nonce))
            .await?;
        if vault
            .subject
            .as_ref()
            .is_some_and(|subject| subject != &identity.sub)
        {
            return Err("Sign in using the ChatGPT account registered in this profile".into());
        }
        vault.subject = Some(identity.sub);
        vault.email = identity.email;
        if !tokens.scope.as_deref().is_some_and(granted) {
            vault.tokens = None;
            vault.needs_consent = true;
            write(root, &vault)?;
            return Err(
                "ChatGPT plan usage was not granted. Continue with ChatGPT again to enable it."
                    .into(),
            );
        }
        vault.tokens = Some(
            tokens
                .into_tokens(None)
                .map_err(|failure| failure.message)?,
        );
        let first = !vault.welcomed;
        vault.welcomed = true;
        vault.needs_consent = false;
        write(root, &vault)?;
        Ok(first)
    }

    pub(super) async fn disconnect(&self, root: &Path) -> Result<Option<String>> {
        let _sign_in = self
            .sign_in
            .try_lock()
            .map_err(|_| "Finish the ChatGPT sign-in before disconnecting")?;
        let _session = self.session.lock().await;
        let mut vault = read(root)?;
        let Some(tokens) = vault.tokens.take() else {
            return Ok(None);
        };
        write(root, &vault)?;
        let client_id = vault
            .client_id
            .as_deref()
            .ok_or("ChatGPT registration is unavailable")?;
        let revoke = || {
            self.client
                .post(format!("{ISSUER}/api/accounts/oauth/revoke"))
                .timeout(Duration::from_secs(8))
                .header("content-type", "application/x-www-form-urlencoded")
                .body(form(&[
                    ("client_id", client_id),
                    ("token", &tokens.refresh),
                    ("token_type_hint", "refresh_token"),
                ]))
                .send()
        };
        let response = revoke().await;
        let response = if response
            .as_ref()
            .map_or(true, |response| response.status().is_server_error())
        {
            tokio::time::sleep(Duration::from_secs(1)).await;
            revoke().await
        } else {
            response
        };
        let revoked = response.is_ok_and(|response| response.status().is_success());
        Ok((!revoked)
            .then(|| "Signed out locally. ChatGPT could not revoke the remote session.".into()))
    }

    pub(super) async fn access(
        &self,
        root: &Path,
    ) -> std::result::Result<Zeroizing<String>, Failure> {
        let _session = self.session.lock().await;
        let mut vault = read(root).map_err(Failure::paused)?;
        let tokens = vault
            .tokens
            .as_ref()
            .ok_or_else(|| Failure::paused("Sign in with ChatGPT in Settings".into()))?;
        if tokens.expires_at > now_seconds() + 90 {
            return Ok(Zeroizing::new(tokens.access.clone()));
        }
        let client_id = vault
            .client_id
            .as_deref()
            .ok_or_else(|| Failure::paused("ChatGPT registration is unavailable".into()))?;
        // Get signing keys before spending a refresh token that may be replaced.
        let keys = self.identity_keys().await?;
        let refreshed = self
            .exchange(&[
                ("grant_type", "refresh_token"),
                ("client_id", client_id),
                ("refresh_token", &tokens.refresh),
                ("resource", RESOURCE),
            ])
            .await;
        let refreshed = match refreshed {
            Ok(response) => response,
            Err(error) if error.invalid_session => {
                vault.tokens = None;
                write(root, &vault).map_err(Failure::paused)?;
                return Err(error.failure);
            }
            Err(error) => return Err(error.failure),
        };
        if let Some(id) = &refreshed.id_token {
            let identity = validate_identity(id, &keys, client_id, None, now_seconds())
                .map_err(Failure::paused)?;
            if vault.subject.as_deref() != Some(&identity.sub) {
                return Err(Failure::paused(
                    "The refreshed ChatGPT account does not match".into(),
                ));
            }
        }
        let refreshed = refreshed.into_tokens(Some(tokens))?;
        let access = Zeroizing::new(refreshed.access.clone());
        vault.tokens = Some(refreshed);
        write(root, &vault).map_err(Failure::paused)?;
        Ok(access)
    }

    async fn exchange(
        &self,
        fields: &[(&str, &str)],
    ) -> std::result::Result<TokenResponse, ExchangeError> {
        let mut response = self
            .client
            .post(format!("{ISSUER}/api/accounts/oauth/token"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form(fields))
            .send()
            .await
            .map_err(auth_transport)?;
        let status = response.status();
        if !status.is_success() {
            if matches!(status.as_u16(), 408 | 429 | 500..=599) {
                return Err(Failure::transient(
                    "ChatGPT sign-in service is temporarily unavailable".into(),
                    super::openai::retry_after(response.headers()),
                )
                .into());
            }
            let bytes = Zeroizing::new(super::openai::read_body(&mut response, 32 * 1024).await?);
            let code = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            return Err(exchange_error(&code));
        }
        let bytes = Zeroizing::new(super::openai::read_body(&mut response, 256 * 1024).await?);
        serde_json::from_slice(&bytes)
            .map_err(|_| Failure::paused("ChatGPT returned an invalid session".into()).into())
    }

    async fn identity(
        &self,
        token: &str,
        client_id: &str,
        nonce: Option<&str>,
    ) -> Result<Identity> {
        let keys = self
            .identity_keys()
            .await
            .map_err(|failure| failure.message)?;
        validate_identity(token, &keys, client_id, nonce, now_seconds())
    }

    async fn identity_keys(&self) -> std::result::Result<Value, Failure> {
        let mut response = self
            .client
            .get(format!("{ISSUER}/.well-known/jwks.json"))
            .send()
            .await
            .map_err(auth_transport)?;
        if !response.status().is_success() {
            return Err(Failure::transient(
                "Could not verify the ChatGPT account".into(),
                None,
            ));
        }
        let bytes = super::openai::read_body(&mut response, 256 * 1024).await?;
        serde_json::from_slice(&bytes)
            .map_err(|_| Failure::transient("Could not read ChatGPT signing keys".into(), None))
    }
}

fn exchange_error(body: &Value) -> ExchangeError {
    let code = body["error"]
        .as_str()
        .or_else(|| body["error"]["code"].as_str());
    let invalid_session = matches!(
        code,
        Some(
            "invalid_grant"
                | "invalid_refresh_token"
                | "token_expired"
                | "refresh_token_expired"
                | "refresh_token_invalidated"
                | "refresh_token_reused"
        )
    );
    let message = if code == Some("invalid_client") {
        "ChatGPT rejected this client registration. Reconnect in Settings."
    } else {
        "ChatGPT authorization expired or was rejected. Sign in again in Settings."
    };
    ExchangeError {
        failure: Failure::paused(message.into()),
        invalid_session,
    }
}

impl TokenResponse {
    fn into_tokens(self, prior: Option<&Tokens>) -> std::result::Result<Tokens, Failure> {
        let scope = self
            .scope
            .or_else(|| prior.map(|tokens| tokens.scope.clone()))
            .unwrap_or_default();
        if !granted(&scope) {
            return Err(Failure::paused(
                "Enable ChatGPT plan usage for Resonance and sign in again.".into(),
            ));
        }
        if !self.token_type.eq_ignore_ascii_case("bearer")
            || self.access_token.is_empty()
            || self.expires_in <= 0
        {
            return Err(Failure::paused(
                "ChatGPT returned an invalid session".into(),
            ));
        }
        Ok(Tokens {
            access: self.access_token,
            refresh: self
                .refresh_token
                .or_else(|| prior.map(|tokens| tokens.refresh.clone()))
                .filter(|token| !token.is_empty())
                .ok_or_else(|| Failure::paused("ChatGPT did not grant offline access".into()))?,
            id_token: self
                .id_token
                .or_else(|| prior.map(|tokens| tokens.id_token.clone()))
                .unwrap_or_default(),
            scope,
            expires_at: now_seconds().saturating_add(self.expires_in),
        })
    }
}

fn granted(scope: &str) -> bool {
    scope
        .split_ascii_whitespace()
        .any(|scope| scope == PERMISSION)
}

fn auth_transport(error: reqwest::Error) -> Failure {
    if error.is_builder() {
        return Failure::terminal("Check the ChatGPT sign-in settings".into());
    }
    Failure::network("Could not reach the ChatGPT sign-in service".into())
}

fn validate_identity(
    token: &str,
    keys: &Value,
    client_id: &str,
    nonce: Option<&str>,
    now: i64,
) -> Result<Identity> {
    let invalid = || "Could not validate the ChatGPT account";
    let (signed, signature) = token.rsplit_once('.').ok_or_else(invalid)?;
    let (header, payload) = signed.split_once('.').ok_or_else(invalid)?;
    let decode = |value: &str| B64.decode(value).map_err(|_| invalid());
    let header: Value = serde_json::from_slice(&decode(header)?).map_err(|_| invalid())?;
    let kid = header["kid"].as_str().ok_or_else(invalid)?;
    if header["alg"] != "RS256" {
        return Err(invalid().into());
    }
    let key = keys["keys"]
        .as_array()
        .and_then(|keys| {
            keys.iter().find(|key| {
                key["kid"] == kid
                    && key["kty"] == "RSA"
                    && key["alg"].as_str().is_none_or(|alg| alg == "RS256")
            })
        })
        .ok_or_else(invalid)?;
    let n = decode(key["n"].as_str().ok_or_else(invalid)?)?;
    let e = decode(key["e"].as_str().ok_or_else(invalid)?)?;
    signature::RsaPublicKeyComponents { n: &n, e: &e }
        .verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            signed.as_bytes(),
            &decode(signature)?,
        )
        .map_err(|_| invalid())?;
    let identity: Identity = serde_json::from_slice(&decode(payload)?).map_err(|_| invalid())?;
    let audience = identity.aud == client_id
        || identity.aud.as_array().is_some_and(|list| {
            list.iter().any(|aud| aud == client_id)
                && (list.len() == 1 || identity.azp.as_deref() == Some(client_id))
        });
    if identity.iss != ISSUER
        || !audience
        || identity.exp <= now
        || identity.sub.is_empty()
        || identity.nbf.is_some_and(|nbf| nbf > now)
        || identity
            .azp
            .as_deref()
            .is_some_and(|party| party != client_id)
        || nonce.is_some_and(|nonce| identity.nonce.as_deref() != Some(nonce))
    {
        return Err(invalid().into());
    }
    Ok(identity)
}

struct Authorization {
    redirect: String,
    verifier: Zeroizing<String>,
    nonce: String,
}

async fn authorize(
    vault: &Vault,
    open: impl FnOnce(&Url) -> Result<()> + Send,
) -> Result<(Zeroizing<String>, String, Authorization)> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(err)?;
    let state = B64.encode(random::<32>()?);
    let attempt = Authorization {
        redirect: format!(
            "http://127.0.0.1:{}{CALLBACK}",
            listener.local_addr().map_err(err)?.port()
        ),
        verifier: Zeroizing::new(B64.encode(random::<32>()?)),
        nonce: B64.encode(random::<32>()?),
    };
    let mut url = Url::parse(&format!("{ISSUER}/api/accounts/authorize")).map_err(err)?;
    {
        let challenge = B64.encode(Sha256::digest(attempt.verifier.as_bytes()));
        let mut query = url.query_pairs_mut();
        query.extend_pairs([
            ("client_id", vault.client_id.as_deref().unwrap_or(DYNAMIC)),
            ("ext_agent_host_id", &vault.host),
            ("response_type", "code"),
            ("redirect_uri", &attempt.redirect),
            ("scope", SCOPE),
            ("resource", RESOURCE),
            ("state", &state),
            ("nonce", &attempt.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if vault.client_id.is_none() {
            query.append_pair("agent_name_hint", "Resonance");
        } else if let Some(email) = &vault.email {
            query.append_pair("login_hint", email);
        }
        if vault.needs_consent {
            query.append_pair("prompt", "consent");
        }
    }
    let (sender, receiver) = oneshot::channel();
    let app = Router::new()
        .route(CALLBACK, get(callback))
        .with_state(Arc::new((state, Mutex::new(Some(sender)))));
    let (shutdown, stopped) = oneshot::channel();
    let server = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = stopped.await;
        })
        .into_future();
    tokio::pin!(server);
    open(&url)?;
    let result = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(180), receiver) => result,
        _ = &mut server => return Err("The ChatGPT sign-in listener stopped".into()),
    };
    let _ = shutdown.send(());
    let _ = tokio::time::timeout(Duration::from_millis(500), &mut server).await;
    let result = result
        .map_err(|_| "ChatGPT sign-in timed out")?
        .map_err(|_| "ChatGPT sign-in ended")?;
    if result.error.is_some() {
        return Err("ChatGPT sign-in was declined or could not be completed".into());
    }
    let client = issued_client(vault.client_id.as_deref(), result.client_id)?;
    let code = result
        .code
        .filter(|value| !value.is_empty())
        .ok_or("ChatGPT did not return an authorization code")?;
    Ok((Zeroizing::new(code), client, attempt))
}

fn issued_client(saved: Option<&str>, issued: Option<String>) -> Result<String> {
    match (saved, issued) {
        (Some(saved), None) => Ok(saved.into()),
        (Some(saved), Some(issued)) if saved == issued => Ok(issued),
        (None, Some(issued)) if issued.starts_with("oaiapp_") && issued.len() <= 256 => Ok(issued),
        _ => Err("ChatGPT returned an invalid client registration".into()),
    }
}

async fn callback(
    State(state): State<CallbackState>,
    Query(result): Query<Callback>,
) -> (
    StatusCode,
    [(&'static str, &'static str); 2],
    Html<&'static str>,
) {
    let headers = [
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
    ];
    if result.state.as_deref() == Some(&state.0)
        && (result.error.is_some() || result.code.is_some())
        && let Ok(mut sender) = state.1.lock()
        && let Some(sender) = sender.take()
    {
        let _ = sender.send(result);
        return (
            StatusCode::OK,
            headers,
            Html(
                "<!doctype html><title>Resonance</title><p>Return to Resonance to see your sign-in status.</p>",
            ),
        );
    }
    (
        StatusCode::BAD_REQUEST,
        headers,
        Html("<!doctype html><title>Resonance</title><p>Invalid or expired sign-in request.</p>"),
    )
}

fn form(fields: &[(&str, &str)]) -> String {
    let mut url = Url::parse(RESOURCE).expect("valid resource URL");
    url.query_pairs_mut().extend_pairs(fields.iter().copied());
    url.query().unwrap_or_default().into()
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut value = [0; N];
    SystemRandom::new()
        .fill(&mut value)
        .map_err(|_| "Could not generate secure sign-in credentials")?;
    Ok(value)
}

fn cipher(root: &Path, create: bool) -> Result<aead::LessSafeKey> {
    let key = match credentials::get(root, ProviderKey::ChatGptVault)? {
        Some(key) => key,
        None if create => {
            let key = Zeroizing::new(B64.encode(Zeroizing::new(random::<32>()?).as_ref()));
            credentials::set(root, ProviderKey::ChatGptVault, Some(key.clone()))?;
            key
        }
        None => return Err("The ChatGPT session credential is missing".into()),
    };
    let bytes = Zeroizing::new(
        B64.decode(key.as_bytes())
            .map_err(|_| "Invalid ChatGPT session credential")?,
    );
    Ok(aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, &bytes)
            .map_err(|_| "Invalid ChatGPT session credential")?,
    ))
}

fn read(root: &Path) -> Result<Vault> {
    let bytes = match std::fs::read(root.join(VAULT)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vault::default()),
        Err(_) => return Err("Could not read the ChatGPT session".into()),
    };
    decrypt(&cipher(root, false)?, Zeroizing::new(bytes))
}

fn decrypt(cipher: &aead::LessSafeKey, mut bytes: Zeroizing<Vec<u8>>) -> Result<Vault> {
    let (nonce, data) = bytes
        .split_at_mut_checked(12)
        .ok_or("Invalid ChatGPT session")?;
    let nonce = aead::Nonce::assume_unique_for_key(
        nonce.try_into().map_err(|_| "Invalid ChatGPT session")?,
    );
    let plaintext = cipher
        .open_in_place(nonce, aead::Aad::from(AAD), data)
        .map_err(|_| "Could not unlock the ChatGPT session")?;
    serde_json::from_slice(plaintext).map_err(|_| "Invalid ChatGPT session".into())
}

fn encrypt(cipher: &aead::LessSafeKey, vault: &Vault) -> Result<([u8; 12], Zeroizing<Vec<u8>>)> {
    let nonce = random::<12>()?;
    let mut data = Zeroizing::new(
        serde_json::to_vec(vault).map_err(|_| "Could not encode the ChatGPT session")?,
    );
    cipher
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(AAD),
            &mut *data,
        )
        .map_err(|_| "Could not protect the ChatGPT session")?;
    Ok((nonce, data))
}

fn write(root: &Path, vault: &Vault) -> Result<()> {
    let (nonce, data) = encrypt(&cipher(root, true)?, vault)?;
    let save = || -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&nonce)?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        file.persist(root.join(VAULT))?;
        Ok(())
    };
    save().map_err(|_| "Could not save the protected ChatGPT session".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn only_rejected_refresh_tokens_invalidate_the_saved_session() {
        for error in [
            serde_json::json!({"error":{"code":"refresh_token_reused"}}),
            serde_json::json!({"error":"invalid_grant"}),
        ] {
            assert!(exchange_error(&error).invalid_session);
        }
        for error in [
            serde_json::json!({"error":"invalid_client"}),
            serde_json::json!({"error":"temporarily_unavailable"}),
            Value::Null,
        ] {
            assert!(!exchange_error(&error).invalid_session);
        }
    }

    #[tokio::test]
    async fn loopback_rejects_wrong_state_and_accepts_the_matching_callback() {
        let (send, receive) = oneshot::channel();
        let vault = Vault {
            host: "urn:uuid:7387b735-f472-42bb-9cef-8454652bae84".into(),
            ..Vault::default()
        };
        let (code, client, attempt) = authorize(&vault, |url| {
            assert_eq!(url.origin().ascii_serialization(), ISSUER);
            let params: HashMap<_, _> = url.query_pairs().into_owned().collect();
            assert_eq!(params["ext_agent_host_id"], vault.host);
            assert_eq!(params["client_id"], DYNAMIC);
            assert_eq!(params["code_challenge_method"], "S256");
            assert!(
                params["scope"]
                    .split_ascii_whitespace()
                    .any(|scope| scope == PERMISSION)
            );
            tokio::spawn(async move {
                let client = Client::new();
                let callback = |state: &str| {
                    let mut url = Url::parse(&params["redirect_uri"]).unwrap();
                    url.query_pairs_mut().extend_pairs([
                        ("code", "fixture-code"),
                        ("client_id", "oaiapp_fixture"),
                        ("state", state),
                    ]);
                    client.get(url)
                };
                let wrong = callback("wrong").send().await.unwrap();
                assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
                let correct = callback(&params["state"]).send().await.unwrap();
                assert_eq!(correct.status(), StatusCode::OK);
                assert_eq!(correct.headers()["referrer-policy"], "no-referrer");
                send.send(params).unwrap();
            });
            Ok(())
        })
        .await
        .unwrap();
        let params = receive.await.unwrap();
        assert_eq!(params["redirect_uri"], attempt.redirect);
        assert_eq!(
            params["code_challenge"],
            B64.encode(Sha256::digest(attempt.verifier.as_bytes()))
        );
        assert_eq!(params["nonce"], attempt.nonce);
        assert_eq!(code.as_str(), "fixture-code");
        assert_eq!(client, "oaiapp_fixture");
    }

    #[test]
    fn session_cipher_rejects_tampering_and_wrong_keys() {
        let cipher = |key| {
            aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &[key; 32]).unwrap())
        };
        let vault = Vault {
            client_id: Some("oaiapp_fixture".into()),
            tokens: Some(Tokens {
                access: "fixture-bearer".into(),
                refresh: "fixture-refresh".into(),
                id_token: "fixture-id".into(),
                scope: SCOPE.into(),
                expires_at: 10,
            }),
            ..Vault::default()
        };
        let (nonce, data) = encrypt(&cipher(1), &vault).unwrap();
        let mut sealed = Zeroizing::new(nonce.to_vec());
        sealed.extend_from_slice(&data);
        assert!(!sealed.windows(14).any(|bytes| bytes == b"fixture-bearer"));
        let opened = decrypt(&cipher(1), sealed.clone()).unwrap();
        assert_eq!(opened.tokens.unwrap().refresh, "fixture-refresh");
        assert!(decrypt(&cipher(2), sealed.clone()).is_err());
        sealed[12] ^= 1;
        assert!(decrypt(&cipher(1), sealed).is_err());
    }
}
