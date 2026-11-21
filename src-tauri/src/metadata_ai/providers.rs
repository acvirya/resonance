use super::provider_http;
use super::{
    Artist, ArtistRole, Configuration, Failure, Fields, LocalizedTitle, MODELS, Outcome, Proposal,
    Result, Source, Usage, Work,
};
use crate::online::{Tools, VideoText};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

type ProviderResult<T> = std::result::Result<T, Failure>;
const OPENROUTER: &str = "https://openrouter.ai/api/v1";

#[derive(Clone)]
pub(super) struct Providers {
    client: Client,
    openrouter: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub supports_reasoning: bool,
    pub prompt_price: Option<f64>,
    pub completion_price: Option<f64>,
    pub cache_read_price: Option<f64>,
    pub cache_write_price: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    pub providers: Vec<Provider>,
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
        })
    }

    pub(super) async fn models(&self) -> Vec<Model> {
        futures_util::future::join_all(MODELS.iter().map(
            |&(id, name, preferred, provider_name)| async move {
                let url = format!("{}/models/{id}/endpoints", self.openrouter);
                let result = provider_http::request(
                    self.client.get(url).timeout(Duration::from_secs(8)),
                    1,
                    |_| {},
                )
                .await;
                let mut providers = catalogue_providers(result.as_ref().ok());
                if providers.is_empty() {
                    providers.push(Provider {
                        id: preferred.into(),
                        name: provider_name.into(),
                        supports_reasoning: true,
                        prompt_price: None,
                        completion_price: None,
                        cache_read_price: None,
                        cache_write_price: None,
                    });
                }
                providers.sort_by_key(|provider| provider.id != preferred);
                Model {
                    id: id.into(),
                    name: name.into(),
                    providers,
                }
            },
        ))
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
            self.extract_text(id, &text, config, key, &mut usage).await
        }
        .await;
        Outcome { usage, result }
    }

    async fn extract_text(
        &self,
        id: &str,
        text: &VideoText,
        config: &Configuration,
        key: &str,
        usage: &mut Usage,
    ) -> ProviderResult<Proposal> {
        let mut body = json!({
            "model":config.model, "provider":{"only":[config.provider],"allow_fallbacks":false,"require_parameters":true},
            "temperature":0, "max_tokens":16384,
            "messages":[
                {"role":"system","content":include_str!("prompt.txt")},
                {"role":"user","content":json!({
                    "raw_title":text.title, "video_description":text.description
                }).to_string()}
            ]
        });
        match config.reasoning.as_str() {
            "default" => {}
            "off" => body["reasoning"] = json!({"enabled":false,"exclude":true}),
            effort => body["reasoning"] = json!({"effort":effort,"exclude":true}),
        }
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
        parse_video_proposal(content, id, &text.title)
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

pub(super) fn valid_provider(id: &str) -> bool {
    (1..=100).contains(&id.len())
        && id.split('/').all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

fn catalogue_providers(data: Option<&Value>) -> Vec<Provider> {
    data.and_then(|data| data["data"]["endpoints"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|endpoint| {
            let id = endpoint["tag"].as_str()?.to_owned();
            if !valid_provider(&id) {
                return None;
            }
            let variant = id.split_once('/').map(|(_, variant)| variant);
            let name = endpoint["provider_name"].as_str().unwrap_or(&id);
            let name =
                variant.map_or_else(|| name.to_owned(), |variant| format!("{name} · {variant}"));
            let pricing = &endpoint["pricing"];
            let price = |key: &str| {
                pricing[key]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .map(|n| n * 1_000_000.0)
            };
            let supports_reasoning =
                endpoint["supported_parameters"]
                    .as_array()
                    .is_some_and(|parameters| {
                        parameters.iter().any(|parameter| {
                            parameter == "reasoning" || parameter == "reasoning_effort"
                        })
                    });
            Some(Provider {
                id,
                name,
                supports_reasoning,
                prompt_price: price("prompt"),
                completion_price: price("completion"),
                cache_read_price: price("input_cache_read"),
                cache_write_price: price("input_cache_write"),
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VideoExtraction {
    titles: Vec<LocalizedTitle>,
    artists: Vec<String>,
    context_description: String,
}

fn parse_video_proposal(content: &str, id: &str, raw_title: &str) -> ProviderResult<Proposal> {
    let trimmed = content.trim();
    let content = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .and_then(|text| text.strip_suffix("```"))
        .unwrap_or(trimmed);
    let extraction: VideoExtraction = serde_json::from_str(content)
        .map_err(|_| failure("Respons metadata model bukan JSON dengan skema yang valid"))?;

    let mut titles_seen = HashSet::new();
    let titles: Vec<_> = extraction
        .titles
        .into_iter()
        .filter_map(|mut title| {
            title.name = clean(&title.name, 240)?;
            title.text_language =
                clean(&title.text_language, 60).unwrap_or_else(|| "unknown".into());
            titles_seen
                .insert((
                    title.text_language.to_lowercase(),
                    title.name.to_lowercase(),
                ))
                .then_some(title)
        })
        .take(20)
        .collect();
    let mut artists_seen = HashSet::new();
    let artists: Vec<_> = extraction
        .artists
        .into_iter()
        .filter_map(|name| {
            let name = clean(&name, 120)?;
            artists_seen.insert(name.to_lowercase()).then_some(Artist {
                name,
                aliases: vec![],
                role: ArtistRole::Credited,
            })
        })
        .take(30)
        .collect();
    let context_description = clean(&extraction.context_description, 4000);
    if titles.is_empty() && artists.is_empty() && context_description.is_none() {
        return Err(failure(
            "Model tidak menemukan metadata dari judul atau deskripsi video",
        ));
    }

    Ok(Proposal {
        fields: Fields {
            title: titles.first().map(|title| title.name.clone()),
            titles,
            artists: (!artists.is_empty()).then_some(artists),
            context_description,
            ..Fields::default()
        },
        video_only: true,
        uncertain: false,
        evidence: Default::default(),
        sources: vec![Source {
            id: 1,
            url: format!("https://www.youtube.com/watch?v={id}"),
            title: raw_title.into(),
            text: String::new(),
        }],
        uncertain_fields: None,
        recording_validated: false,
        recording: None,
        provenance: None,
    })
}

fn clean(value: &str, max: usize) -> Option<String> {
    let value: String = value.trim().chars().take(max).collect();
    (!value.is_empty()).then_some(value)
}

fn read_count(value: &Value) -> i64 {
    value
        .as_i64()
        .filter(|count| (0..=1_000_000_000).contains(count))
        .unwrap_or(0)
}

fn read_openrouter_usage(data: &Value, usage: &mut Usage) {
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
    const SONG: &str = "abcdefghijk";

    #[tokio::test]
    async fn extracts_multilingual_titles_from_only_the_linked_video_text() {
        use axum::{Json, Router, http::HeaderMap, routing::post};

        let input = VideoText {
            title: "【オリジナル曲】「致川流的无名诗」川への名のなき詩 【Akie秋绘】Carmen Anonymum ad Flumen".into(),
            description: "《致川流的无名诗》\n演唱 Akie 秋绘\n音乐制作 魚咕噜".into(),
        };
        let expected_input =
            json!({"raw_title": input.title, "video_description": input.description});
        let router = Router::new().route(
            "/chat/completions",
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
                SONG,
                &input,
                &Configuration::default(),
                "synthetic-key",
                &mut usage,
            )
            .await
            .unwrap_or_else(|error| panic!("{}", error.message));
        server.abort();
        assert!(proposal.video_only);
        assert_eq!(proposal.fields.title.as_deref(), Some("致川流的无名诗"));
        assert_eq!(proposal.fields.titles.len(), 3);
        assert_eq!(proposal.fields.titles[2].text_language, "Latin");
        assert_eq!(proposal.fields.artists.unwrap()[0].name, "Akie 秋绘");
        assert!(proposal.fields.album.is_none());
        assert_eq!(usage.completion_tokens, 900);
        assert_eq!(usage.tavily_credits, 0);
    }

    #[test]
    fn accepts_partial_results_and_rejects_invalid_response_shapes() {
        let proposal = parse_video_proposal(
            r#"{"titles":[],"artists":[],"context_description":"An instrumental recording."}"#,
            SONG,
            "Raw",
        )
        .unwrap_or_else(|error| panic!("{}", error.message));
        assert!(proposal.fields.title.is_none());
        assert!(proposal.fields.artists.is_none());
        assert_eq!(
            proposal.fields.context_description.as_deref(),
            Some("An instrumental recording.")
        );
        for invalid in [
            r#"{"titles":[],"artists":[],"context_description":""}"#,
            r#"{"titles":["Title"],"artists":[],"context_description":"Context"}"#,
            r#"{"titles":[],"artists":[],"context_description":"Context","album":"Unexpected"}"#,
        ] {
            assert!(parse_video_proposal(invalid, SONG, "Raw").is_err());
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
                    row["sources"] = json!(proposal.sources);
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
