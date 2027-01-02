use super::{Configuration, Failure, Outcome, Proposal, Result, Usage, Work};
use super::{
    model_catalogue::Route,
    openrouter_catalogue::{Catalogue, Model, RequestSettings, ResponseFormat},
    provider_http,
};
use crate::catalogue::metadata::{
    Fields, LocalizedTitle, clean, normalize_artists, normalize_titles,
};
use crate::youtube_resolver::{VideoText, YoutubeResolver};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

type ProviderResult<T> = std::result::Result<T, Failure>;
const OPENROUTER: &str = "https://openrouter.ai/api/v1";

#[derive(Serialize)]
struct BatchSubmission<'a> {
    endpoint: &'static str,
    model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<Value>,
    // The streaming Batch endpoint requires its configuration fields first.
    requests: [Value; 1],
}

#[derive(Clone)]
pub(super) struct Providers {
    client: Client,
    openrouter: String,
    catalogue: Catalogue,
}

impl Providers {
    pub(super) fn new() -> Result<Self> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(45))
            .build()
            .map_err(super::err)?;
        Ok(Self {
            client,
            openrouter: OPENROUTER.into(),
            catalogue: Catalogue::default(),
        })
    }

    pub(super) async fn models(&self, refresh: bool) -> ProviderResult<Vec<Model>> {
        self.catalogue
            .models(&self.client, &self.openrouter, refresh)
            .await
    }

    pub(super) async fn routes(&self, model: &str, refresh: bool) -> ProviderResult<Vec<Route>> {
        self.catalogue
            .routes(&self.client, &self.openrouter, model, refresh)
            .await
    }

    pub(super) async fn settings(&self, config: &Configuration) -> ProviderResult<RequestSettings> {
        self.catalogue
            .request_settings(&self.client, &self.openrouter, config)
            .await
    }

    #[cfg(test)]
    pub(super) async fn extract(
        &self,
        resolver: &YoutubeResolver,
        work: &Work,
        config: &Configuration,
        key: &str,
    ) -> Outcome {
        let mut usage = Usage::default();
        let result = async {
            let settings = self.settings(config).await?;
            let text = self.video_text(resolver, work, None).await?;
            self.extract_text_with_settings(&text, config, key, &mut usage, settings, work.manual)
                .await
        }
        .await;
        Outcome { usage, result }
    }

    pub(super) async fn video_text(
        &self,
        resolver: &YoutubeResolver,
        work: &Work,
        parent: Option<u64>,
    ) -> ProviderResult<VideoText> {
        let id = work
            .track
            .youtube_id
            .as_deref()
            .ok_or_else(|| failure("Missing YouTube ID"))?;
        let mut text = resolver.video_text(id, parent).await.map_err(|error| {
            let message = format!("Could not retrieve the YouTube description: {error}");
            if crate::network::is_transport(&error) {
                Failure::network(message)
            } else {
                Failure::transient(message, None)
            }
        })?;
        if text.title.is_empty() {
            text.title.clone_from(&work.input_title);
        }
        Ok(text)
    }

    #[cfg(test)]
    async fn extract_text(
        &self,
        text: &VideoText,
        config: &Configuration,
        key: &str,
        usage: &mut Usage,
    ) -> ProviderResult<Proposal> {
        let settings = self.settings(config).await?;
        self.extract_text_with_settings(text, config, key, usage, settings, true)
            .await
    }

    pub(super) async fn extract_text_with_settings(
        &self,
        text: &VideoText,
        config: &Configuration,
        key: &str,
        usage: &mut Usage,
        settings: RequestSettings,
        manual: bool,
    ) -> ProviderResult<Proposal> {
        let body = chat_body(text, config, settings);
        let request = self
            .post(
                format!("{}/chat/completions", self.openrouter),
                key,
                body.to_string(),
            )
            .timeout(Duration::from_secs(180));
        let data = provider_http::extraction_request(request, manual, |data| {
            read_openrouter_usage(data, usage);
        })
        .await?;
        read_proposal(&data)
    }

    pub(super) async fn submit_batch(
        &self,
        text: &VideoText,
        token: &str,
        config: &Configuration,
        key: &str,
        settings: RequestSettings,
    ) -> ProviderResult<String> {
        let mut chat = chat_body(text, config, settings);
        if let Some(fields) = chat.as_object_mut() {
            fields.remove("model");
            fields.remove("provider");
        }
        let model = config
            .model
            .strip_suffix(":batch")
            .ok_or_else(|| failure("Invalid batch model"))?;
        let request = BatchSubmission {
            endpoint: "/v1/chat/completions",
            model,
            provider: (!config.provider.is_empty())
                .then(|| json!({"only":[config.provider],"allow_fallbacks":false})),
            requests: [json!({"custom_id":token,"body":chat})],
        };
        let request =
            serde_json::to_string(&request).map_err(|_| failure("Invalid batch request"))?;
        let response = provider_http::batch_submit(self.post(
            format!("{}/batches", self.openrouter),
            key,
            request,
        ))
        .await?;
        response["id"].as_str().filter(|id| valid_batch_id(id))
            .map(str::to_owned)
            .ok_or_else(|| failure("OpenRouter did not return a batch ID. Check the batch in OpenRouter before retrying."))
    }

    pub(super) async fn poll_batch(
        &self,
        id: &str,
        token: &str,
        key: &str,
    ) -> ProviderResult<BatchPoll> {
        if !valid_batch_id(id) {
            return Err(failure("Invalid batch ID"));
        }
        let response = provider_http::batch_poll(
            self.client
                .get(format!("{}/batches/{id}", self.openrouter))
                .bearer_auth(key),
        )
        .await?;
        read_batch(&response, token)
    }

    fn post(&self, url: String, key: &str, body: String) -> RequestBuilder {
        self.client
            .post(url)
            .bearer_auth(key)
            .header("Content-Type", "application/json")
            .body(body)
    }
}

pub(super) enum BatchPoll {
    Waiting,
    Finished(Outcome),
}

fn valid_batch_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

fn read_batch(data: &Value, token: &str) -> ProviderResult<BatchPoll> {
    match data["status"].as_str() {
        Some("validating" | "in_progress" | "finalizing") => return Ok(BatchPoll::Waiting),
        Some("completed" | "failed" | "expired" | "cancelled") => {}
        _ => return Err(failure("Unknown OpenRouter batch status")),
    }
    let mut usage = Usage::default();
    read_openrouter_usage(data, &mut usage);
    let result = match data["status"].as_str() {
        Some("completed") => {
            let row = data["results"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["custom_id"] == token));
            let response = row.map(|row| &row["response"]);
            match response {
                Some(response) if response["status_code"] == 200 => {
                    let body = &response["body"];
                    if data["usage"].is_null() {
                        read_openrouter_usage(body, &mut usage);
                    } else if let Some(cached) =
                        body.pointer("/usage/prompt_tokens_details/cached_tokens")
                    {
                        usage.cached_tokens = read_count(cached);
                    }
                    read_proposal(body)
                }
                _ => Err(failure(
                    "OpenRouter could not extract metadata for this track. Check the batch details in OpenRouter or retry.",
                )),
            }
        }
        Some("expired") => Err(failure(
            "The OpenRouter batch expired. Try extracting again.",
        )),
        Some("cancelled") => Err(failure("The provider cancelled the OpenRouter batch.")),
        _ => Err(failure(
            "OpenRouter rejected the batch. Check the batch details in OpenRouter or choose another provider.",
        )),
    };
    Ok(BatchPoll::Finished(Outcome { usage, result }))
}

fn read_proposal(data: &Value) -> ProviderResult<Proposal> {
    let choice = &data["choices"][0];
    match choice["finish_reason"].as_str() {
        Some("length") => {
            return Err(failure(
                "The model response was cut off. Try a lower reasoning setting or another model.",
            ));
        }
        Some("content_filter" | "error") => {
            return Err(failure(
                "OpenRouter ended the response before the metadata was complete.",
            ));
        }
        _ => {}
    }
    let content = choice["message"]["content"]
        .as_str()
        .ok_or_else(|| failure("OpenRouter returned no metadata"))?;
    parse_video_proposal(content)
}

fn failure(message: &str) -> Failure {
    Failure::terminal(message.into())
}

fn chat_body(text: &VideoText, config: &Configuration, settings: RequestSettings) -> Value {
    let mut body = json!({
        "model": config.model,
        "max_tokens": settings.max_tokens,
        "messages": [
            {"role":"system","content":include_str!("prompt.txt")},
            {"role":"user","content":video_input(text)}
        ]
    });
    let mut routing = serde_json::Map::new();
    if !config.provider.is_empty() {
        routing.insert("only".into(), json!([config.provider]));
        routing.insert("allow_fallbacks".into(), json!(false));
    }
    if settings.reasoning.is_some() || settings.format != ResponseFormat::Prompt {
        routing.insert("require_parameters".into(), json!(true));
    }
    if !routing.is_empty() {
        body["provider"] = Value::Object(routing);
    }
    if let Some(reasoning) = settings.reasoning {
        body["reasoning"] = reasoning;
    }
    match settings.format {
        ResponseFormat::Prompt => {}
        ResponseFormat::JsonObject => body["response_format"] = json!({"type":"json_object"}),
        ResponseFormat::JsonSchema => {
            body["response_format"] = json!({
                "type":"json_schema",
                "json_schema": {
                    "name":"music_metadata",
                    "strict":true,
                    "schema": metadata_schema()
                }
            })
        }
    }
    body
}

pub(super) fn metadata_schema() -> Value {
    json!({
        "type":"object",
        "additionalProperties":false,
        "required":["titles","artists","context_description"],
        "properties":{
            "titles":{"type":"array","items":{
                "type":"object","additionalProperties":false,
                "required":["text_language","name"],
                "properties":{"text_language":{"type":"string"},"name":{"type":"string"}}
            }},
            "artists":{"type":"array","items":{"type":"string"}},
            "context_description":{"type":"string"}
        }
    })
}

pub(super) fn video_input(text: &VideoText) -> String {
    json!({"raw_title": text.title, "video_description": text.description}).to_string()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VideoExtraction {
    titles: Vec<LocalizedTitle>,
    artists: Vec<String>,
    context_description: String,
}

pub(super) fn parse_video_proposal(content: &str) -> ProviderResult<Proposal> {
    let trimmed = content.trim();
    let content = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .and_then(|text| text.strip_suffix("```"))
        .unwrap_or(trimmed);
    let extraction: VideoExtraction = serde_json::from_str(content).map_err(|_| {
        failure("The model did not return valid metadata in the expected JSON format")
    })?;

    let titles = normalize_titles(extraction.titles);
    let artists = normalize_artists(extraction.artists);
    let context_description = clean(&extraction.context_description, 4000);
    if titles.is_empty() && artists.is_empty() && context_description.is_none() {
        return Err(failure(
            "The model found no metadata in the video title or description",
        ));
    }

    Ok(Proposal {
        fields: Fields {
            titles,
            artists,
            context_description,
        },
    })
}

pub(super) fn read_count(value: &Value) -> i64 {
    value
        .as_i64()
        .filter(|count| (0..=1_000_000_000).contains(count))
        .unwrap_or(0)
}

fn read_openrouter_usage(data: &Value, usage: &mut Usage) {
    if let Some(provider) = data["provider"].as_str().filter(|name| !name.is_empty()) {
        usage.actual_provider = Some(provider.into());
    }
    if let Some(model) = data["model"].as_str().filter(|id| !id.is_empty()) {
        usage.actual_model = Some(model.into());
    }
    let upstream = &data["usage"];
    usage.prompt_tokens += read_count(&upstream["prompt_tokens"]);
    usage.completion_tokens += read_count(&upstream["completion_tokens"]);
    usage.cached_tokens += read_count(&upstream["prompt_tokens_details"]["cached_tokens"]);
    if let Some(cost) = upstream["cost"]
        .as_f64()
        .filter(|cost| cost.is_finite() && *cost >= 0.0)
    {
        usage.cost = Some(usage.cost.unwrap_or(0.0) + cost);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn extracts_multilingual_titles_from_only_the_linked_video_text() {
        use axum::{
            Json, Router,
            http::HeaderMap,
            routing::{get, post},
        };

        let input = VideoText {
            title: "【オリジナル曲】「致川流的无名诗」川への名のなき詩 【Akie秋绘】Carmen Anonymum ad Flumen".into(),
            description: "《致川流的无名诗》\n演唱 Akie 秋绘\n音乐制作 魚咕噜".into(),
        };
        let expected_input =
            json!({"raw_title": input.title, "video_description": input.description});
        let model = Configuration::default().model;
        let endpoints_url = format!("/models/{model}/endpoints");
        let router = Router::new()
            .route("/models", get(move |headers: HeaderMap| async move {
                assert!(!headers.contains_key("authorization"));
                Json(json!({"data":[{
                    "id":model, "architecture":{"input_modalities":["text"],"output_modalities":["text"]},
                    "endpoints":["/api/v1/chat/completions"]
                }]}))
            }))
            .route(&endpoints_url, get(|| async { Json(json!({"data":{"endpoints":[]}})) }))
            .route("/chat/completions",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let expected_input = expected_input.clone();
                async move {
                    assert_eq!(headers["authorization"], "Bearer synthetic-key");
                    assert_eq!(body["max_tokens"], 16384);
                    assert!(body.get("tools").is_none());
                    let messages = body["messages"].as_array().unwrap();
                    assert_eq!(messages.len(), 2);
                    assert_eq!(messages[0]["content"], include_str!("prompt.txt"));
                    let input: Value =
                        serde_json::from_str(messages[1]["content"].as_str().unwrap()).unwrap();
                    assert_eq!(input, expected_input);
                    Json(json!({
                        "choices":[{"finish_reason":"stop", "message":{"content":json!({
                            "titles":[
                                {"text_language":"Chinese","name":"致川流的无名诗"},
                                {"text_language":"Japanese","name":"川への名のなき詩"},
                                {"text_language":"Latin","name":"Carmen Anonymum ad Flumen"},
                                {"text_language":"latin","name":"Carmen Anonymum ad Flumen"}
                            ],
                            "artists":["Akie 秋绘","Akie 秋绘"],
                            "context_description":"An original song about time and growth."
                        }).to_string()}}],
                        "model":"openai/gpt-oss-20b", "provider":"Test provider",
                        "usage":{"prompt_tokens":250,"completion_tokens":900,"cost":0.0002}
                    }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut providers = Providers::new().unwrap();
        providers.openrouter = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut usage = Usage::default();
        let proposal = providers
            .extract_text(
                &input,
                &Configuration::default(),
                "synthetic-key",
                &mut usage,
            )
            .await
            .unwrap_or_else(|error| panic!("{}", error.message));
        server.abort();
        assert_eq!(proposal.fields.titles.len(), 3);
        assert_eq!(proposal.fields.titles[2].text_language, "Latin");
        assert_eq!(proposal.fields.artists[0], "Akie 秋绘");
        assert_eq!(usage.completion_tokens, 900);
        assert_eq!(usage.actual_provider.as_deref(), Some("Test provider"));
    }

    #[tokio::test]
    async fn submits_and_polls_openrouter_batch_using_distinct_urls_and_one_usage_record() {
        use axum::{
            Json, Router,
            http::HeaderMap,
            routing::{get, post},
        };
        let app = Router::new()
            .route("/batches", post(|headers: HeaderMap, body: String| async move {
                assert_eq!(headers["authorization"], "Bearer synthetic-key");
                assert!(body.starts_with(r#"{"endpoint":"/v1/chat/completions","model":"vendor/model","provider":{"#));
                assert!(body.find(r#""provider":{"#).unwrap() < body.find(r#""requests":["#).unwrap());
                let body: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(body["model"], "vendor/model");
                assert_eq!(body["endpoint"], "/v1/chat/completions");
                assert_eq!(body["provider"], json!({"only":["fixture"],"allow_fallbacks":false}));
                assert_eq!(body["requests"][0]["custom_id"], "job");
                assert!(body["requests"][0]["body"].get("provider").is_none());
                assert_eq!(body["requests"][0]["body"]["max_tokens"], 16384);
                assert_eq!(body["requests"][0]["body"]["reasoning"]["effort"], "high");
                (axum::http::StatusCode::ACCEPTED, Json(json!({"id":"batch-123","status":"validating"})))
            }))
            .route("/batches/batch-123", get(|headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer synthetic-key");
                Json(json!({
                    "status":"completed", "provider":"Fixture", "model":"vendor/resolved",
                    "usage":{"prompt_tokens":50,"completion_tokens":100,"cost":0.0002},
                    "results":[{"custom_id":"different","response":null},
                        {"custom_id":"job","response":{"status_code":200,"body":{
                            "usage":{"prompt_tokens":50,"completion_tokens":100,"cost":0.0002,
                                "prompt_tokens_details":{"cached_tokens":15}},
                            "choices":[{"finish_reason":"stop","message":{"content":json!({
                                "titles":[{"text_language":"English","name":"Title"}],
                                "artists":["Artist"],"context_description":"Context"
                            }).to_string()}}]
                        }}}
                    ]
                }))
            }))
            .route("/batches/pending", get(|| async { Json(json!({"status":"in_progress"})) }))
            .route("/batches/failed", get(|| async {
                Json(json!({"status":"failed","error":{"message":"Provider rejected the batch"}}))
            }))
            .route("/batches/missing", get(|| async { axum::http::StatusCode::GONE }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut providers = Providers::new().unwrap();
        providers.openrouter = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let config = Configuration {
            model: "vendor/model:batch".into(),
            provider: "fixture".into(),
            ..Configuration::default()
        };
        let input = VideoText {
            title: "Original".into(),
            description: "Video description".into(),
        };
        let settings = RequestSettings {
            reasoning: Some(json!({"effort":"high"})),
            max_tokens: 16384,
            format: ResponseFormat::JsonSchema,
            batch: true,
        };
        let id = providers
            .submit_batch(&input, "job", &config, "synthetic-key", settings)
            .await
            .ok()
            .unwrap();
        assert_eq!(id, "batch-123");
        let BatchPoll::Finished(outcome) = providers
            .poll_batch(&id, "job", "synthetic-key")
            .await
            .ok()
            .unwrap()
        else {
            panic!("Batch should be completed")
        };
        assert_eq!(outcome.result.ok().unwrap().fields.artists, ["Artist"]);
        assert_eq!(outcome.usage.prompt_tokens, 50);
        assert_eq!(outcome.usage.completion_tokens, 100);
        assert_eq!(outcome.usage.cached_tokens, 15);
        assert_eq!(outcome.usage.cost, Some(0.0002));
        assert_eq!(outcome.usage.actual_provider.as_deref(), Some("Fixture"));
        assert!(matches!(
            providers
                .poll_batch("pending", "job", "synthetic-key")
                .await,
            Ok(BatchPoll::Waiting)
        ));
        assert!(matches!(
            providers.poll_batch("failed", "job", "synthetic-key").await,
            Ok(BatchPoll::Finished(Outcome { result: Err(_), .. }))
        ));
        assert!(
            providers
                .poll_batch("missing", "job", "synthetic-key")
                .await
                .is_err()
        );
        assert!(!valid_batch_id("../invalid"));
        server.abort();
    }

    #[test]
    fn accepts_partial_results_and_rejects_invalid_response_shapes() {
        let proposal = parse_video_proposal(
            r#"{"titles":[],"artists":[],"context_description":"An instrumental recording."}"#,
        )
        .unwrap_or_else(|error| panic!("{}", error.message));
        assert!(proposal.fields.artists.is_empty());
        assert_eq!(
            proposal.fields.context_description.as_deref(),
            Some("An instrumental recording.")
        );
        for invalid in [
            r#"{"titles":[],"artists":[],"context_description":""}"#,
            r#"{"titles":["Title"],"artists":[],"context_description":"Context"}"#,
            r#"{"titles":[],"artists":[],"context_description":"Context","album":"Unexpected"}"#,
        ] {
            assert!(parse_video_proposal(invalid).is_err());
        }
    }

    #[tokio::test]
    #[ignore = "Calls YouTube extractors and OpenRouter using paid credentials"]
    async fn live_metadata_benchmark() {
        use std::{env, fs::OpenOptions, io::Write};

        let read_env = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is required"));
        let openrouter_key = read_env("OPENROUTER_API_KEY");
        let output = read_env("RESONANCE_METADATA_BENCHMARK_OUTPUT");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)
            .unwrap();
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../../../tests/fixtures/metadata-benchmark.json"
        ))
        .unwrap();
        let mut config = Configuration::default();
        if let Ok(model) = env::var("RESONANCE_METADATA_BENCHMARK_MODEL") {
            config.model = model;
            config.provider = read_env("RESONANCE_METADATA_BENCHMARK_PROVIDER");
        }
        if let Ok(reasoning) = env::var("RESONANCE_METADATA_BENCHMARK_REASONING") {
            config.reasoning = reasoning;
        }
        let providers = Providers::new().unwrap();
        let resolver = YoutubeResolver::new(crate::youtube_resolver::Tools::default());
        let mut results = Vec::with_capacity(cases.len());
        for case in cases {
            let id = case["youtubeId"].as_str().unwrap();
            let title = case["title"].as_str().unwrap();
            let work = Work {
                track: serde_json::from_value(json!({
                    "id":format!("youtube:{id}"), "youtubeId":id, "source":"youtube",
                    "title":title, "duration":0
                }))
                .unwrap(),
                input_title: title.into(),
                token: "benchmark".into(),
                attempt: 1,
                manual: true,
                batch: None,
            };
            let started = std::time::Instant::now();
            let outcome = providers
                .extract(&resolver, &work, &config, &openrouter_key)
                .await;
            let mut row = json!({"youtubeId":id, "usage":outcome.usage, "elapsedMs":started.elapsed().as_millis(), "videoOnly":true,
                                 "model":config.model, "provider":config.provider, "reasoning":config.reasoning});
            match outcome.result {
                Ok(proposal) => {
                    row["fields"] = json!(proposal.fields);
                }
                Err(error) => row["error"] = json!(error.message),
            }
            eprintln!(
                "{id}: {}",
                if row.get("error").is_some() {
                    "failed"
                } else {
                    "extracted"
                }
            );
            results.push(row);
        }
        serde_json::to_writer_pretty(&mut file, &results).unwrap();
        file.write_all(b"\n").unwrap();
    }
}
