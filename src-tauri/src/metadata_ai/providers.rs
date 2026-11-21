use super::{
    Configuration, Failure, Fields, LocalizedTitle, Outcome, Proposal, Result, Usage, Work, clean,
    normalize_artists, normalize_titles,
};
use super::{
    openrouter_catalogue::{Catalogue, Model, RequestSettings, ResponseFormat, Route},
    provider_http,
};
use crate::online::{Tools, VideoText};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

type ProviderResult<T> = std::result::Result<T, Failure>;
const OPENROUTER: &str = "https://openrouter.ai/api/v1";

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

    pub(super) async fn extract(
        &self,
        tools: &Tools,
        work: &Work,
        config: &Configuration,
        key: &str,
    ) -> Outcome {
        let mut usage = Usage::default();
        let result = async {
            let id = work
                .track
                .youtube_id
                .as_deref()
                .ok_or_else(|| failure("ID YouTube tidak tersedia"))?;
            let mut text = tools.video_text(id).await.map_err(|error| {
                let message = format!("Deskripsi YouTube tidak dapat diambil: {error}");
                Failure::transient(message, None)
            })?;
            if text.title.is_empty() {
                text.title.clone_from(&work.input_title);
            }
            self.extract_text(&text, config, key, &mut usage).await
        }
        .await;
        Outcome { usage, result }
    }

    async fn extract_text(
        &self,
        text: &VideoText,
        config: &Configuration,
        key: &str,
        usage: &mut Usage,
    ) -> ProviderResult<Proposal> {
        let settings = self.settings(config).await?;
        let body = chat_body(text, config, settings);
        let request = self
            .post(format!("{}/chat/completions", self.openrouter), key, body)
            .timeout(Duration::from_secs(180));
        let data = provider_http::extraction_request(request, |data| {
            read_openrouter_usage(data, usage);
        })
        .await?;
        let choice = &data["choices"][0];
        if choice["finish_reason"] == "length" {
            return Err(failure(
                "Respons model terpotong. Coba reasoning yang lebih rendah atau model lain.",
            ));
        }
        let content = choice["message"]["content"]
            .as_str()
            .ok_or_else(|| failure("OpenRouter tidak mengembalikan metadata"))?;
        parse_video_proposal(content)
    }

    fn post(&self, url: String, key: &str, body: Value) -> RequestBuilder {
        self.client
            .post(url)
            .bearer_auth(key)
            .header("Content-Type", "application/json")
            .body(body.to_string())
    }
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
            {"role":"user","content":json!({
                "raw_title":text.title, "video_description":text.description
            }).to_string()}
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
                    "schema": {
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
                    }
                }
            })
        }
    }
    body
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VideoExtraction {
    titles: Vec<LocalizedTitle>,
    artists: Vec<String>,
    context_description: String,
}

fn parse_video_proposal(content: &str) -> ProviderResult<Proposal> {
    let trimmed = content.trim();
    let content = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .and_then(|text| text.strip_suffix("```"))
        .unwrap_or(trimmed);
    let extraction: VideoExtraction = serde_json::from_str(content)
        .map_err(|_| failure("Respons metadata model bukan JSON dengan skema yang valid"))?;

    let titles = normalize_titles(extraction.titles);
    let artists = normalize_artists(extraction.artists);
    let context_description = clean(&extraction.context_description, 4000);
    if titles.is_empty() && artists.is_empty() && context_description.is_none() {
        return Err(failure(
            "Model tidak menemukan metadata dari judul atau deskripsi video",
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

fn read_count(value: &Value) -> i64 {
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
        let tools = Tools::default();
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
            };
            let started = std::time::Instant::now();
            let outcome = providers
                .extract(&tools, &work, &config, &openrouter_key)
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
