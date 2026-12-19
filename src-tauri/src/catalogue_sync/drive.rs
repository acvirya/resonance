use super::{Result, protocol::MAX_BODY};
use futures_util::StreamExt;
use reqwest::{Client, Response, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use zeroize::Zeroizing;

#[cfg(desktop)]
pub(super) const SCOPE: &str = "https://www.googleapis.com/auth/drive.appdata";
const DRIVE: &str = "https://www.googleapis.com/drive/v3/";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const PAGE_SIZE: &str = "200";

pub(super) fn client() -> Result<Client> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(55))
        .build()
        .map_err(|_| "Could not initialize Google Drive networking.".into())
}

pub(super) async fn body(response: Response, limit: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err("A Google Drive sync response exceeded the size limit.".into());
    }
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| "The Google Drive connection was interrupted.")?;
        if bytes.len() + chunk.len() > limit {
            return Err("A Google Drive sync response exceeded the size limit.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn send(request: reqwest::RequestBuilder) -> Result<Response> {
    request.send().await.map_err(|error| {
        if error.is_timeout() {
            "The Google Drive request timed out.".into()
        } else {
            "Could not reach Google Drive. Sync will retry when the connection is available.".into()
        }
    })
}

pub(super) const REAUTHORIZE: &str =
    "Google authorization expired or was revoked. Reconnect Google Drive.";

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct File {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub trashed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Files {
    #[serde(default)]
    pub files: Vec<File>,
    pub next_page_token: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Change {
    pub file_id: Option<String>,
    #[serde(default)]
    pub removed: bool,
    pub file: Option<File>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Changes {
    #[serde(default)]
    pub changes: Vec<Change>,
    pub next_page_token: Option<String>,
    pub new_start_page_token: Option<String>,
}

pub(super) trait Remote: Sync {
    async fn start(&self) -> Result<String>;
    async fn list(&self, next: Option<&str>) -> Result<Files>;
    async fn changes(&self, cursor: &str) -> Result<Changes>;
    async fn read(&self, id: &str) -> Result<String>;
    async fn reserve(&self) -> Result<String>;
    async fn create(&self, id: &str, name: &str, content: &str) -> Result<()>;
}

pub(super) struct Drive {
    client: Client,
    token: Zeroizing<String>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

impl Drive {
    pub fn new(client: Client, token: Zeroizing<String>) -> Self {
        Self { client, token }
    }
    fn url(part: &str, query: &[(&str, &str)]) -> Url {
        let mut url = Url::parse(DRIVE)
            .expect("Drive base URL")
            .join(part)
            .expect("Drive method URL");
        url.query_pairs_mut().extend_pairs(query.iter().copied());
        url
    }
    fn get(&self, url: Url) -> reqwest::RequestBuilder {
        self.client.get(url).bearer_auth(self.token.as_str())
    }
    async fn check(response: Response) -> Result<Response> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        match status {
            StatusCode::UNAUTHORIZED => Err(REAUTHORIZE.into()),
            StatusCode::GONE => Err(super::HISTORY_LOST.into()),
            StatusCode::NOT_FOUND => Err(super::HISTORY_LOST.into()),
            StatusCode::TOO_MANY_REQUESTS => {
                Err("Google Drive is rate limiting sync. It will retry shortly.".into())
            }
            StatusCode::FORBIDDEN => {
                let reason = body(response, 64 * 1024)
                    .await
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                let temporary = reason
                    .as_ref()
                    .and_then(|v| v["error"]["errors"].as_array())
                    .is_some_and(|items| {
                        items.iter().any(|item| {
                            matches!(
                                item["reason"].as_str(),
                                Some(
                                    "rateLimitExceeded"
                                        | "userRateLimitExceeded"
                                        | "dailyLimitExceeded"
                                )
                            )
                        })
                    });
                if temporary {
                    Err("Google Drive is rate limiting sync. It will retry shortly.".into())
                } else {
                    Err("Google Drive denied access or the app data quota was exceeded.".into())
                }
            }
            status if status.is_server_error() => {
                Err("Google Drive is temporarily unavailable.".into())
            }
            _ => Err(format!("Google Drive returned HTTP {}.", status.as_u16())),
        }
    }
    async fn json<T: serde::de::DeserializeOwned>(&self, url: Url) -> Result<T> {
        let response = Self::check(send(self.get(url)).await?).await?;
        let bytes = body(response, MAX_BODY).await?;
        serde_json::from_slice(&bytes)
            .map_err(|_| "Google Drive returned an invalid sync response.".into())
    }
    pub async fn account(&self) -> Result<String> {
        let value: Value = self
            .json(Self::url("about", &[("fields", "user(permissionId)")]))
            .await?;
        value["user"]["permissionId"]
            .as_str()
            .filter(|id| valid_id(id))
            .map(str::to_owned)
            .ok_or_else(|| "Google Drive did not identify the authorized account.".into())
    }
}

impl Remote for Drive {
    async fn start(&self) -> Result<String> {
        let value: Value = self
            .json(Self::url(
                "changes/startPageToken",
                &[("fields", "startPageToken")],
            ))
            .await?;
        value["startPageToken"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Google Drive did not return a changes cursor.".into())
    }
    async fn list(&self, next: Option<&str>) -> Result<Files> {
        let mut params = vec![
            ("spaces", "appDataFolder"),
            (
                "q",
                "trashed = false and name contains 'resonance-catalogue-'",
            ),
            ("fields", "nextPageToken,files(id,name,trashed)"),
            ("pageSize", PAGE_SIZE),
        ];
        if let Some(next) = next {
            params.push(("pageToken", next));
        }
        self.json(Self::url("files", &params)).await
    }
    async fn changes(&self, cursor: &str) -> Result<Changes> {
        self.json(Self::url(
            "changes",
            &[
                ("spaces", "appDataFolder"),
                ("pageToken", cursor),
                ("includeRemoved", "true"),
                ("pageSize", PAGE_SIZE),
                (
                    "fields",
                    "nextPageToken,newStartPageToken,changes(fileId,removed,file(id,name,trashed))",
                ),
            ],
        ))
        .await
    }
    async fn read(&self, id: &str) -> Result<String> {
        if !valid_id(id) {
            return Err("Google Drive returned an invalid file ID.".into());
        }
        let response = Self::check(
            send(self.get(Self::url(&format!("files/{id}"), &[("alt", "media")]))).await?,
        )
        .await?;
        String::from_utf8(body(response, MAX_BODY).await?)
            .map_err(|_| "Invalid catalogue sync file encoding.".into())
    }
    async fn reserve(&self) -> Result<String> {
        let value: Value = self
            .json(Self::url(
                "files/generateIds",
                &[("count", "1"), ("space", "appDataFolder")],
            ))
            .await?;
        value["ids"][0]
            .as_str()
            .filter(|id| valid_id(id))
            .map(str::to_owned)
            .ok_or_else(|| "Google Drive did not reserve a sync file ID.".into())
    }
    async fn create(&self, id: &str, name: &str, content: &str) -> Result<()> {
        if !valid_id(id) {
            return Err("Invalid reserved Google Drive file ID.".into());
        }
        let boundary = format!("resonance-{}", uuid::Uuid::new_v4());
        let metadata =
            json!({"id":id,"name":name,"parents":["appDataFolder"],"mimeType":"application/json"});
        let form = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n\
             --{boundary}\r\nContent-Type: application/json\r\n\r\n{content}\r\n--{boundary}--\r\n"
        );
        let response = send(
            self.client
                .post(format!("{UPLOAD}?uploadType=multipart&fields=id"))
                .bearer_auth(self.token.as_str())
                .header(
                    "Content-Type",
                    format!("multipart/related; boundary={boundary}"),
                )
                .body(form),
        )
        .await?;
        if response.status() == StatusCode::CONFLICT {
            return if self.read(id).await? == content {
                Ok(())
            } else {
                Err(super::HISTORY_LOST.into())
            };
        }
        let response = Self::check(response).await?;
        let bytes = body(response, 64 * 1024).await?;
        let result: Value = serde_json::from_slice(&bytes)
            .map_err(|_| "Google Drive returned an invalid upload response.")?;
        if result["id"].as_str() != Some(id) {
            return Err(super::HISTORY_LOST.into());
        }
        Ok(())
    }
}
