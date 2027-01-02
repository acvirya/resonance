use super::{
    Configuration, Failure, OpenAiAuth, Proposal, Result, Service, Usage,
    model_catalogue::{ModelOption, Prices, ReasoningOptions, Route},
    provider_http,
    providers::{metadata_schema, parse_video_proposal, read_count, video_input},
};
use crate::youtube_resolver::VideoText;
use reqwest::{Client, RequestBuilder, Response, header::HeaderMap};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};

type ProviderResult<T> = std::result::Result<T, Failure>;
const BASE: &str = "https://api.openai.com/v1";
const MAX_OUTPUT: u64 = 16_384;
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

struct Capabilities {
    efforts: &'static [&'static str],
    can_disable: bool,
    default: Option<&'static str>,
    prices: Prices,
}

// The API Models endpoint lists IDs and does not advertise modalities or capabilities.
// These entries use OpenAI's published Structured Outputs, reasoning and standard pricing.
fn capabilities(model: &str) -> Option<Capabilities> {
    let (input, output, read, write, efforts, can_disable, default) = match model {
        "gpt-6.2-astra" => (8.0, 40.0, 0.4, Some(10.0), EFFORTS, false, None),
        "gpt-6.2-sol" => (2.0, 10.0, 0.1, Some(2.5), EFFORTS, false, None),
        "gpt-6.1-sol" => (2.0, 10.0, 0.1, Some(2.5), EFFORTS, false, Some("medium")),
        "gpt-6.1-terra" => (1.0, 5.0, 0.05, Some(1.25), EFFORTS, true, Some("medium")),
        "gpt-6-luna" => (0.1, 0.5, 0.01, Some(0.125), EFFORTS, true, Some("medium")),
        "gpt-5-mini" => (
            0.25,
            2.0,
            0.025,
            None,
            &["minimal", "low", "medium", "high"][..],
            false,
            Some("medium"),
        ),
        "gpt-4.1-mini" => (0.4, 1.6, 0.1, None, &[][..], false, None),
        _ => return None,
    };
    Some(Capabilities {
        efforts,
        can_disable,
        default,
        prices: Prices {
            prompt_price: Some(input),
            completion_price: Some(output),
            cache_read_price: Some(read),
            cache_write_price: write,
        },
    })
}

pub(super) fn label(auth: OpenAiAuth) -> &'static str {
    match auth {
        OpenAiAuth::ApiKey => "OpenAI API",
        OpenAiAuth::ChatGpt => "ChatGPT plan",
    }
}

pub(super) fn route(model: &str, auth: OpenAiAuth) -> Route {
    let caps = capabilities(model);
    let efforts = caps.as_ref().map_or(&[][..], |caps| caps.efforts);
    let can_disable = caps.as_ref().is_some_and(|caps| caps.can_disable);
    Route {
        id: String::new(),
        name: label(auth).into(),
        prices: if auth == OpenAiAuth::ApiKey {
            caps.as_ref()
                .map(|caps| caps.prices.clone())
                .unwrap_or_default()
        } else {
            Prices::default()
        },
        max_completion_tokens: (auth == OpenAiAuth::ApiKey).then_some(MAX_OUTPUT),
        reasoning: ReasoningOptions {
            efforts: efforts.iter().map(|effort| (*effort).into()).collect(),
            default_effort: caps.and_then(|caps| caps.default).map(str::to_owned),
            default_enabled: None,
            mandatory: !efforts.is_empty() && !can_disable,
            can_disable,
            max_budget: None,
        },
    }
}

fn validate_settings(config: &Configuration) -> ProviderResult<()> {
    if !config.provider.is_empty() {
        return Err(terminal("OpenAI uses its own provider route"));
    }
    if config.open_ai_auth == OpenAiAuth::ApiKey && capabilities(&config.model).is_none() {
        return Err(terminal(
            "Choose a supported OpenAI API model in Metadata Manager",
        ));
    }
    let options = route(&config.model, config.open_ai_auth).reasoning;
    if config.reasoning != "default"
        && !(config.reasoning == "off" && options.can_disable)
        && !options.efforts.contains(&config.reasoning)
    {
        return Err(terminal(
            "The selected reasoning effort is unavailable for this OpenAI model",
        ));
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct OpenAi {
    client: Client,
    base: String,
}

impl OpenAi {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(super::err)?,
            base: BASE.into(),
        })
    }

    pub(super) async fn models(
        &self,
        auth: OpenAiAuth,
        token: &str,
    ) -> ProviderResult<Vec<ModelOption>> {
        let mut response = send(
            self.client
                .get(format!("{}/models", self.base))
                .bearer_auth(token),
            auth,
        )
        .await?;
        let bytes = read_body(&mut response, MAX_RESPONSE).await?;
        let data: Value = serde_json::from_slice(&bytes)
            .map_err(|_| terminal("OpenAI returned an invalid model catalogue"))?;
        parse_models(&data, auth)
    }

    pub(super) async fn validate_selection(
        &self,
        config: &Configuration,
        token: &str,
    ) -> ProviderResult<()> {
        validate_settings(config)?;
        let id = Service::OpenAi.model_id(&config.model);
        if !self
            .models(config.open_ai_auth, token)
            .await?
            .iter()
            .any(|model| model.id == id)
        {
            return Err(terminal(
                "This model is unavailable for the selected OpenAI connection",
            ));
        }
        Ok(())
    }

    pub(super) async fn extract(
        &self,
        text: &VideoText,
        config: &Configuration,
        token: &str,
        usage: &mut Usage,
    ) -> ProviderResult<Proposal> {
        let auth = config.open_ai_auth;
        usage.actual_provider = Some(label(auth).into());
        let body = response_body(text, config)?;
        let mut response = send(
            self.client
                .post(format!("{}/responses", self.base))
                .bearer_auth(token)
                .header("content-type", "application/json")
                .body(body.to_string())
                .timeout(Duration::from_secs(180)),
            auth,
        )
        .await?;
        let data = match auth {
            OpenAiAuth::ApiKey => {
                let bytes = read_body(&mut response, MAX_RESPONSE).await?;
                serde_json::from_slice(&bytes)
                    .map_err(|_| terminal("OpenAI returned an invalid response"))?
            }
            OpenAiAuth::ChatGpt => stream_result(&mut response).await?,
        };
        read_proposal(&data, usage)
    }
}

fn parse_models(data: &Value, auth: OpenAiAuth) -> ProviderResult<Vec<ModelOption>> {
    let key = if auth == OpenAiAuth::ApiKey {
        "data"
    } else {
        "models"
    };
    let list = data[key]
        .as_array()
        .ok_or_else(|| terminal("OpenAI returned an invalid model catalogue"))?;
    let mut seen = std::collections::HashSet::new();
    let models = list
        .iter()
        .filter_map(|row| {
            let (id, name) = match auth {
                OpenAiAuth::ApiKey => {
                    let id = row["id"].as_str()?;
                    capabilities(id)?;
                    (id, id)
                }
                OpenAiAuth::ChatGpt => {
                    if row["visibility"] != "list" {
                        return None;
                    }
                    let id = row["slug"].as_str()?;
                    (
                        id,
                        row["display_name"]
                            .as_str()
                            .filter(|name| !name.is_empty())
                            .unwrap_or(id),
                    )
                }
            };
            if id.is_empty()
                || id.len() > 256
                || !id
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || b"-_.:".contains(&ch))
                || !seen.insert(id)
            {
                return None;
            }
            Some(ModelOption {
                id: Service::OpenAi.model_id(id),
                name: name.into(),
                batch: false,
            })
        })
        .collect();
    Ok(models)
}

fn response_body(text: &VideoText, config: &Configuration) -> ProviderResult<Value> {
    validate_settings(config)?;
    let stream = config.open_ai_auth == OpenAiAuth::ChatGpt;
    let mut body = json!({
        "model": config.model,
        "input": [
            {"role": "developer", "content": include_str!("prompt.txt")},
            {"role": "user", "content": video_input(text)}
        ],
        "store": false,
        "stream": stream
    });
    if capabilities(&config.model).is_some() {
        body["text"] = json!({"format": {
            "type": "json_schema", "name": "music_metadata", "strict": true, "schema": metadata_schema()
        }});
    }
    if !stream {
        body["max_output_tokens"] = json!(MAX_OUTPUT);
    }
    if config.reasoning != "default" {
        let effort = if config.reasoning == "off" {
            "none"
        } else {
            &config.reasoning
        };
        body["reasoning"] = json!({"effort": effort});
    }
    Ok(body)
}

fn read_proposal(response: &Value, usage: &mut Usage) -> ProviderResult<Proposal> {
    let upstream = &response["usage"];
    usage.prompt_tokens = read_count(&upstream["input_tokens"]);
    usage.completion_tokens = read_count(&upstream["output_tokens"]);
    usage.cached_tokens = read_count(&upstream["input_tokens_details"]["cached_tokens"]);
    usage.actual_model = response["model"]
        .as_str()
        .filter(|model| !model.is_empty())
        .map(str::to_owned);
    match response["status"].as_str() {
        Some("completed") => {}
        Some("incomplete") => {
            return Err(terminal(
                "OpenAI returned incomplete metadata. Try a lower reasoning effort or another model.",
            ));
        }
        _ => return Err(response_failure(&response["error"])),
    }
    let content = response["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "message" && item["role"] == "assistant")
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .filter(|item| item["type"] == "output_text")
        .filter_map(|item| item["text"].as_str())
        .collect::<String>();
    if content.is_empty() {
        return Err(terminal("OpenAI returned no metadata"));
    }
    parse_video_proposal(&content)
}

async fn stream_result(response: &mut Response) -> ProviderResult<Value> {
    let mut pending = Vec::new();
    let mut event = Vec::new();
    let mut received = 0;
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        received += chunk.len();
        if received > MAX_RESPONSE {
            return Err(terminal("The OpenAI response is too large"));
        }
        pending.extend_from_slice(&chunk);
        let mut consumed = 0;
        for raw in pending.split_inclusive(|byte| *byte == b'\n') {
            let Some(line) = raw.strip_suffix(b"\n") else {
                break;
            };
            consumed += raw.len();
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if let Some(data) = line.strip_prefix(b"data:") {
                event.extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
                event.push(b'\n');
            } else if line.is_empty() && !event.is_empty() {
                let result = stream_event(&event)?;
                event.clear();
                if let Some(result) = result {
                    return Ok(result);
                }
            }
        }
        pending.drain(..consumed);
    }
    Err(Failure::transient(
        "OpenAI stopped streaming before metadata was ready".into(),
        None,
    ))
}

fn stream_event(bytes: &[u8]) -> ProviderResult<Option<Value>> {
    if bytes == b"[DONE]\n" {
        return Ok(None);
    }
    let data: Value = serde_json::from_slice(bytes)
        .map_err(|_| terminal("OpenAI returned an invalid stream event"))?;
    match data["type"].as_str() {
        Some("response.completed" | "response.incomplete" | "response.failed") => {
            Ok(Some(data["response"].clone()))
        }
        Some("error") => Err(response_failure(&data)),
        _ => Ok(None),
    }
}

fn response_failure(data: &Value) -> Failure {
    match data["code"].as_str() {
        Some(
            "rate_limit_exceeded"
            | "server_error"
            | "overloaded"
            | "temporarily_unavailable"
            | "subscription_sharing_usage_unavailable"
            | "subscription_sharing_user_unavailable",
        ) => Failure::transient("OpenAI temporarily stopped the extraction".into(), None),
        Some(code) if usage_limit(code) => {
            Failure::paused("The selected OpenAI connection reached its usage limit".into())
        }
        _ => terminal("OpenAI could not complete the extraction"),
    }
}

async fn send(request: RequestBuilder, auth: OpenAiAuth) -> ProviderResult<Response> {
    let mut response = request.send().await.map_err(transport)?;
    let status = response.status().as_u16();
    if response.status().is_success() {
        return Ok(response);
    }
    let after = retry_after(response.headers());
    let code = if matches!(status, 400 | 401 | 403 | 429) {
        read_body(&mut response, 32 * 1024)
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|data| data["error"]["code"].as_str().map(str::to_owned))
    } else {
        None
    };
    Err(match status {
        400 if code.as_deref() == Some("subscription_sharing_unsupported_capability") =>
            terminal("This ChatGPT plan connection does not support the requested model or setting."),
        403 if code.as_deref() == Some("subscription_sharing_user_not_eligible") =>
            Failure::paused("This ChatGPT account or workspace is ineligible for plan usage.".into()),
        401 | 403 => Failure::paused(match auth {
            OpenAiAuth::ApiKey => "OpenAI rejected this API key or its permissions. Check the key in Settings.",
            OpenAiAuth::ChatGpt => "ChatGPT plan access was rejected. Reconnect in Settings and verify your plan permissions.",
        }.into()),
        429 if code.as_deref().is_some_and(usage_limit) =>
            Failure::paused("The selected OpenAI connection reached its usage limit".into()),
        408 | 409 | 429 | 500..=599 => Failure::transient(format!("OpenAI is temporarily unavailable ({status})"), after.or(Some(Duration::from_secs(5)))),
        404 => terminal("The selected OpenAI model is unavailable for this connection"),
        _ => terminal(&format!("OpenAI rejected the request ({status}). Check the model and settings.")),
    })
}

fn usage_limit(code: &str) -> bool {
    matches!(
        code,
        "insufficient_quota" | "usage_limit_reached" | "subscription_sharing_usage_limit_exceeded"
    )
}

pub(super) async fn read_body(response: &mut Response, limit: usize) -> ProviderResult<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if bytes.len() + chunk.len() > limit {
            return Err(terminal("The OpenAI response is too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    provider_http::retry_after(headers, SystemTime::now())
}

fn transport(error: reqwest::Error) -> Failure {
    if error.is_builder() {
        return terminal("Check the OpenAI request settings");
    }
    Failure::network("Could not reach OpenAI or finish reading its response".into())
}

fn terminal(message: &str) -> Failure {
    Failure::terminal(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        body::Body,
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::{get, post},
    };

    #[tokio::test]
    async fn discovers_models_and_extracts_with_the_selected_connection() {
        let response = json!({
            "status": "completed", "model": "gpt-6.2-sol",
            "usage": {"input_tokens": 40, "output_tokens": 25, "input_tokens_details": {"cached_tokens": 8}},
            "output": [{"type": "message", "role": "assistant", "content": [{
                "type":"output_text", "text": json!({
                    "titles":[{"text_language":"Japanese","name":"夜"}],
                    "artists":["Fixture singer"],"context_description":"From the video."
                }).to_string()
            }]}]
        });
        let app = Router::new()
            .route(
                "/models",
                get(|headers: HeaderMap| async move {
                    Json(match headers["authorization"].to_str().unwrap() {
                        "Bearer fixture-key" => {
                            json!({"data":[{"id":"gpt-6.2-sol"},{"id":"gpt-image"}]})
                        }
                        "Bearer fixture-plan" => json!({"models":[
                            {"slug":"gpt-6.2-sol","display_name":"GPT-6.2 Sol","visibility":"list"},
                            {"slug":"hidden-model","visibility":"hidden"}
                        ]}),
                        _ => panic!("unexpected credential"),
                    })
                }),
            )
            .route(
                "/responses",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let response = response.clone();
                    async move {
                        assert_eq!(body["model"], "gpt-6.2-sol");
                        assert_eq!(body["store"], false);
                        assert_eq!(body["reasoning"]["effort"], "low");
                        assert_eq!(body["text"]["format"]["strict"], true);
                        assert!(body["input"].to_string().contains("Fixture video"));
                        match headers["authorization"].to_str().unwrap() {
                            "Bearer fixture-key" => {
                                assert_eq!(body["max_output_tokens"], MAX_OUTPUT);
                                assert_eq!(body["stream"], false);
                                Json(response).into_response()
                            }
                            "Bearer fixture-plan" => {
                                assert!(body.get("max_output_tokens").is_none());
                                assert_eq!(body["stream"], true);
                                let event = format!(
                                    "data: {}\r\n\r\n",
                                    json!({
                                        "type": "response.completed", "response": response
                                    })
                                );
                                let chunks = futures_util::stream::iter([
                                    Ok::<_, std::io::Error>(event[..15].to_owned()),
                                    Ok(event[15..].to_owned()),
                                ]);
                                (
                                    [("content-type", "text/event-stream")],
                                    Body::from_stream(chunks),
                                )
                                    .into_response()
                            }
                            _ => panic!("unexpected credential"),
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let provider = OpenAi {
            client: Client::new(),
            base,
        };
        for (auth, credential) in [
            (OpenAiAuth::ApiKey, "fixture-key"),
            (OpenAiAuth::ChatGpt, "fixture-plan"),
        ] {
            let models = provider.models(auth, credential).await.unwrap();
            assert_eq!(models.len(), 1);
            assert_eq!(models[0].id, "openai/openai/gpt-6.2-sol");
            assert_eq!(
                route("gpt-6.2-sol", auth).prices.prompt_price.is_some(),
                auth == OpenAiAuth::ApiKey
            );
            let config = Configuration {
                service: Service::OpenAi,
                open_ai_auth: auth,
                model: "gpt-6.2-sol".into(),
                reasoning: "low".into(),
                ..Configuration::default()
            };
            provider
                .validate_selection(&config, credential)
                .await
                .unwrap();
            let mut usage = Usage::default();
            let proposal = provider
                .extract(
                    &VideoText {
                        title: "Fixture video".into(),
                        description: "Fixture description".into(),
                    },
                    &config,
                    credential,
                    &mut usage,
                )
                .await
                .unwrap();
            assert_eq!(
                serde_json::to_value(proposal).unwrap()["fields"]["artists"][0],
                "Fixture singer"
            );
            assert_eq!(
                (
                    usage.prompt_tokens,
                    usage.completion_tokens,
                    usage.cached_tokens
                ),
                (40, 25, 8)
            );
            assert_eq!(usage.actual_provider.as_deref(), Some(label(auth)));
        }
        server.abort();
    }

    #[tokio::test]
    async fn distinguishes_rate_limiting_from_exhausted_quota() {
        let error = |code| {
            (
                StatusCode::TOO_MANY_REQUESTS,
                [("retry-after", "23")],
                Json(json!({"error":{"code":code}})),
            )
        };
        let app = Router::new()
            .route(
                "/limited",
                get(move || async move { error("rate_limit_exceeded") }),
            )
            .route(
                "/quota",
                get(move || async move { error("subscription_sharing_usage_limit_exceeded") }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = Client::new();
        let limited = send(client.get(format!("{base}/limited")), OpenAiAuth::ApiKey)
            .await
            .unwrap_err();
        assert!(limited.retry && !limited.pause);
        assert_eq!(limited.retry_after, Some(Duration::from_secs(23)));
        let quota = send(client.get(format!("{base}/quota")), OpenAiAuth::ChatGpt)
            .await
            .unwrap_err();
        assert!(quota.pause);
        server.abort();
    }
}
