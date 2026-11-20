use super::provider_http::{self, Service};
use super::{
    Configuration, Failure, MODELS, Outcome, Proposal, Result, Source, Usage, Work, provenance,
    recording,
};
use reqwest::{Client, RequestBuilder, Url};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;

#[cfg(test)]
use {
    super::Fields,
    serde::Deserialize,
    std::collections::{BTreeMap, HashSet},
};

type ProviderResult<T> = std::result::Result<T, Failure>;
const OPENROUTER: &str = "https://openrouter.ai/api/v1";
const TAVILY: &str = "https://api.tavily.com";

#[derive(Clone)]
pub(super) struct Providers {
    client: Client,
    tavily: String,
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
            tavily: TAVILY.into(),
            openrouter: OPENROUTER.into(),
        })
    }

    pub(super) async fn models(&self) -> Vec<Model> {
        futures_util::future::join_all(MODELS.iter().map(
            |&(id, name, preferred, provider_name)| async move {
                let url = format!("{}/models/{id}/endpoints", self.openrouter);
                let result = provider_http::request(
                    Service::OpenRouter,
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
        work: &Work,
        config: &Configuration,
        tavily_key: &str,
        openrouter_key: &str,
    ) -> Outcome {
        let mut usage = Usage::default();
        let result = self
            .extract_inner(work, config, tavily_key, openrouter_key, &mut usage)
            .await;
        Outcome { usage, result }
    }

    async fn extract_inner(
        &self,
        work: &Work,
        config: &Configuration,
        tavily_key: &str,
        openrouter_key: &str,
        usage: &mut Usage,
    ) -> ProviderResult<Proposal> {
        let youtube_id = work
            .track
            .youtube_id
            .as_deref()
            .ok_or_else(|| failure("ID YouTube tidak tersedia"))?;
        let title = clip(&work.input_title, 280);
        let artist = work.input_artist.as_deref().map(|artist| clip(artist, 75));
        let target = recording::Target {
            id: youtube_id,
            title: &title,
            artist: artist.as_deref(),
        };
        let query = [Some(title.as_str()), artist.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let mut docs = self.search(&query, tavily_key, usage).await?;
        // Look for a dedicated release while search results still contain the page titles.
        if !docs.iter().any(|doc| {
            recording::release_priority(doc, target).is_some() || {
                let text = doc.text.to_lowercase();
                recording::relation(doc, target) == recording::Relation::TargetVideo
                    && has_credits(&text)
                    && has_release(&text)
            }
        }) {
            let term = if query
                .chars()
                .any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}'))
            {
                "公式 リリース アーティスト クレジット"
            } else {
                "official release artist performer credits"
            };
            let title = recording::without_video_suffix(&title);
            let artist = artist.as_deref().unwrap_or_default();
            docs.extend(
                self.search(&format!("{title} {artist} {term}"), tavily_key, usage)
                    .await?,
            );
        }
        let mut urls = Vec::new();
        if !docs.iter().any(|doc| {
            let text = doc.text.to_lowercase();
            recording::relation(doc, target) == recording::Relation::TargetVideo
                && text.chars().count() >= 350
                && has_credits(&text)
                && has_release(&text)
        }) {
            urls.push(format!("https://www.youtube.com/watch?v={youtube_id}"));
        }
        let mut release_pages: Vec<_> = docs
            .iter()
            .filter_map(|doc| {
                recording::release_priority(doc, target).map(|priority| (priority, doc))
            })
            .collect();
        release_pages.sort_by_key(|(priority, _)| *priority);
        let max_urls = urls.len() + 2;
        for (_, doc) in release_pages {
            if !urls.contains(&doc.url) {
                urls.push(doc.url.clone());
                if urls.len() == max_urls {
                    break;
                }
            }
        }
        if !urls.is_empty() {
            let extracted = self.tavily(
                "extract", tavily_key,
                json!({"urls":urls,"extract_depth":"basic","format":"markdown","include_usage":true,"timeout":20}),
                usage,
            ).await?;
            for mut doc in documents(&extracted, true) {
                if doc.title == doc.url
                    && let Some(snippet) = docs.iter().find(|old| same_document(old, &doc))
                {
                    doc.title = snippet.title.clone();
                }
                docs.insert(0, doc);
            }
        }
        let sources = rank_sources(docs, target);
        if sources.is_empty() {
            return Err(failure("Tavily tidak menemukan sumber untuk lagu ini"));
        }
        let assessment = recording::assess(&sources, target);
        let evidence: Vec<_> = sources
            .iter()
            .filter_map(|source| {
                let classified = &assessment.sources[&source.id];
                if !classified.relation.confirms_recording() && !classified.is_release_candidate() {
                    return None;
                }
                let mut evidence = json!(source);
                evidence["recordingRelation"] = json!(classified.relation);
                evidence["recordingRelationship"] = json!(classified.relationship);
                Some(evidence)
            })
            .collect();
        if evidence.is_empty() {
            return Err(failure(
                "Tavily tidak menemukan sumber yang cocok untuk rekaman ini",
            ));
        }
        let mut body = json!({
            "model":config.model, "provider":{"only":[config.provider],"allow_fallbacks":false,"require_parameters":true},
            "temperature":0, "max_tokens":3500,
            "messages":[
                {"role":"system","content":include_str!("prompt.txt")},
                {"role":"user","content":json!({
                    "track":{"youtubeId":youtube_id,"sourceTitle":title,"sourceArtist":artist},
                    "evidence":evidence
                }).to_string()}
            ]
        });
        match config.reasoning.as_str() {
            "default" => {}
            "off" => body["reasoning"] = json!({"enabled":false,"exclude":true}),
            effort => body["reasoning"] = json!({"effort":effort,"exclude":true}),
        }
        let request = self.post(
            format!("{}/chat/completions", self.openrouter),
            openrouter_key,
            body,
        );
        let data = provider_http::extraction_request(Service::OpenRouter, request, |data| {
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
        parse_proposal(content, sources, target, assessment)
    }

    async fn search(
        &self,
        query: &str,
        key: &str,
        usage: &mut Usage,
    ) -> ProviderResult<Vec<Source>> {
        let body = json!({
            "query":query,"search_depth":"basic","topic":"general","max_results":5,
            "include_answer":false,"include_raw_content":false,"auto_parameters":false,"include_usage":true
        });
        let response = self.tavily("search", key, body, usage).await?;
        Ok(documents(&response, false))
    }

    async fn tavily(
        &self,
        path: &str,
        key: &str,
        body: Value,
        usage: &mut Usage,
    ) -> ProviderResult<Value> {
        let request = self.post(format!("{}/{path}", self.tavily), key, body);
        provider_http::extraction_request(Service::Tavily, request, |data| {
            usage.tavily_credits += read_count(&data["usage"]["credits"]);
        })
        .await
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

fn clip(value: &str, limit: usize) -> String {
    value
        .chars()
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn documents(value: &Value, raw: bool) -> Vec<Source> {
    value["results"]
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(|result| {
            let mut url = Url::parse(result["url"].as_str()?).ok()?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return None;
            }
            url.set_fragment(None);
            let content = result[if raw { "raw_content" } else { "content" }].as_str()?;
            let text = content
                .lines()
                .take_while(|line| {
                    !matches!(
                        line.trim()
                            .trim_start_matches('#')
                            .trim()
                            .to_ascii_lowercase()
                            .as_str(),
                        "transcript" | "related" | "statistics"
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            let text = clip(&text, if raw { 3000 } else { 1250 });
            if text.is_empty() {
                return None;
            }
            let title = clip(result["title"].as_str().unwrap_or(url.as_str()), 220);
            Some(Source {
                id: 0,
                url: url.into(),
                title,
                text,
            })
        })
        .collect()
}

fn has_credits(text: &str) -> bool {
    [
        "vocal",
        "singer",
        "sung by",
        "performer",
        "official artist",
        "composed by",
        "music by",
        "歌唱",
        "演唱",
        "ボーカル",
        "歌手",
        "アーティスト",
        "作曲",
    ]
    .iter()
    .any(|term| text.contains(term))
}

pub(super) fn has_release(text: &str) -> bool {
    [
        "released",
        "release date",
        "first release",
        "on sale",
        "リリース",
        "発売",
        "配信日",
        "发行",
        "發行",
        "발매",
    ]
    .iter()
    .any(|term| text.contains(term))
}

fn same_document(left: &Source, right: &Source) -> bool {
    left.url == right.url
        || recording::video_id(&left.url)
            .is_some_and(|id| recording::video_id(&right.url).as_ref() == Some(&id))
}

fn rank_sources(docs: Vec<Source>, target: recording::Target<'_>) -> Vec<Source> {
    let mut sources: Vec<Source> = Vec::new();
    for doc in docs {
        if let Some(existing) = sources.iter_mut().find(|old| same_document(old, &doc)) {
            if existing.title == existing.url && doc.title != doc.url {
                existing.title = doc.title;
            }
            if !existing.text.contains(&doc.text) {
                // Reserve room for a search excerpt even when the extracted page fills the budget.
                let excerpt = clip(&doc.text, 1250);
                let page = clip(&existing.text, 3000 - excerpt.chars().count() - 1);
                existing.text = format!("{page}\n{excerpt}");
            }
        } else {
            sources.push(doc);
        }
    }
    sources.sort_by_key(|doc| recording::relation(doc, target));
    sources.truncate(8);
    for (index, source) in sources.iter_mut().enumerate() {
        source.id = index as u32 + 1;
        if source.title == source.url
            && recording::relation(source, target) == recording::Relation::TargetVideo
        {
            source.title = target.title.to_owned();
        }
    }
    sources
}

fn parse_proposal(
    content: &str,
    sources: Vec<Source>,
    target: recording::Target<'_>,
    assessment: recording::Assessment,
) -> ProviderResult<Proposal> {
    let invalid = |_| failure("Model mengembalikan JSON metadata yang tidak valid");
    let content = content.trim();
    let payload = content
        .strip_prefix("```json")
        .or_else(|| content.strip_prefix("```"))
        .and_then(|body| body.strip_suffix("```"))
        .unwrap_or(content);
    let extraction = serde_json::from_str(payload).map_err(invalid)?;
    let proposal = provenance::build(extraction, sources, target, assessment).map_err(invalid)?;
    if proposal
        .provenance
        .as_ref()
        .is_none_or(|fields| fields.values().all(|field| field.claims.is_empty()))
    {
        return Err(failure(
            "Model tidak menemukan metadata dengan bukti yang dapat diperiksa",
        ));
    }
    Ok(proposal)
}

#[cfg(test)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Match {
    Matched,
    Uncertain,
}

#[cfg(test)]
fn parse_legacy_fixture(
    content: &str,
    sources: Vec<Source>,
    target: recording::Target<'_>,
) -> ProviderResult<Proposal> {
    let invalid = || failure("Model mengembalikan JSON metadata yang tidak valid");
    let mut object: serde_json::Map<String, Value> =
        serde_json::from_str(content.trim()).map_err(|_| invalid())?;
    let matched: Match = serde_json::from_value(object.remove("match").ok_or_else(invalid)?)
        .map_err(|_| invalid())?;
    let mut evidence: BTreeMap<String, Vec<u32>> =
        serde_json::from_value(object.remove("evidence").ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
    let mut uncertain_fields: Option<Vec<String>> = object
        .remove("uncertainFields")
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| invalid())?;
    let mut fields: Fields =
        serde_json::from_value(Value::Object(object)).map_err(|_| invalid())?;
    evidence.retain(|_, ids| {
        ids.retain(|id| sources.iter().any(|source| source.id == *id));
        ids.sort_unstable();
        ids.dedup();
        !ids.is_empty()
    });
    for value in [
        &mut fields.title,
        &mut fields.album,
        &mut fields.version_label,
    ] {
        *value = value
            .take()
            .map(|v| clip(&v, 240))
            .filter(|v| !v.is_empty());
    }
    clean_aliases(&mut fields.alternative_titles);
    clean_aliases(&mut fields.alternative_album_titles);
    if let Some(groups) = fields.artist_groups.as_mut() {
        clean_aliases(groups);
    }
    if let Some(artists) = fields.artists.as_mut() {
        artists.truncate(30);
        artists.retain_mut(|artist| {
            artist.name = clip(&artist.name, 120);
            clean_aliases(&mut artist.aliases);
            !artist.name.is_empty()
        });
        if artists.is_empty() {
            fields.artists = None;
        }
    }
    if let Some(uncertain) = uncertain_fields.as_mut() {
        let keys = serde_json::to_value(Fields::default()).map_err(|_| invalid())?;
        uncertain.retain(|key| keys.get(key).is_some());
    }
    let mut proposal = Proposal {
        fields,
        uncertain: matches!(matched, Match::Uncertain),
        evidence,
        sources,
        uncertain_fields,
        recording_validated: true,
        recording: None,
        provenance: None,
    };
    recording::validate(&mut proposal, target);
    let fields = &proposal.fields;
    let meaningful = fields.title.is_some()
        || fields.artists.is_some()
        || fields.album.is_some()
        || !fields.alternative_titles.is_empty()
        || !fields.alternative_album_titles.is_empty()
        || fields
            .artist_groups
            .as_ref()
            .is_some_and(|groups| !groups.is_empty())
        || fields.release_year.is_some()
        || fields.version_label.is_some()
        || fields.is_cover.is_some()
        || fields.is_instrumental.is_some();
    if !meaningful {
        return Err(failure(
            "Model tidak menemukan metadata dengan bukti yang dapat diperiksa",
        ));
    }
    Ok(proposal)
}

#[cfg(test)]
fn clean_aliases(values: &mut Vec<String>) {
    values.truncate(20);
    let mut seen = HashSet::new();
    values.retain_mut(|value| {
        *value = clip(value, 200);
        !value.is_empty() && seen.insert(value.clone())
    });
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
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::post,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    const SONG: &str = "abcdefghijk";

    #[tokio::test]
    #[ignore = "Calls Tavily and OpenRouter using paid credentials"]
    async fn live_metadata_benchmark() {
        use std::{env, fs::OpenOptions, io::Write};

        let read_env = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is required"));
        let tavily_key = read_env("TAVILY_API_KEY");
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
                input_artist: case["artist"].as_str().map(str::to_owned),
                token: "benchmark".into(),
                attempt: 1,
            };
            let started = std::time::Instant::now();
            let outcome = providers
                .extract(&work, &config, &tavily_key, &openrouter_key)
                .await;
            let mut row = json!({"youtubeId":id, "usage":outcome.usage, "elapsedMs":started.elapsed().as_millis(),
                                 "model":config.model, "provider":config.provider, "reasoning":config.reasoning});
            match outcome.result {
                Ok(proposal) => {
                    row["fields"] = json!(proposal.fields);
                    row["recording"] = json!(proposal.recording);
                    row["provenance"] = json!(proposal.provenance);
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

    fn parse_for_video(content: &str, sources: Vec<Source>, id: &str) -> ProviderResult<Proposal> {
        parse_legacy_fixture(
            content,
            sources,
            recording::Target {
                id,
                title: "Test version",
                artist: None,
            },
        )
    }

    fn model_json() -> Value {
        json!({
            "match":"uncertain", "title":"Test version",
            "alternativeTitles":["Alias","Other","Alias"], "versionLabel":null,
            "artists":[{"name":"Singer","aliases":[],"role":"vocal"}],
            "artistGroups":null,"album":"Unsupported","alternativeAlbumTitles":[],
            "releaseYear":2022,"isCover":false,"isInstrumental":false,
            "evidence":{"title":[2,1,1],"alternativeTitles":[1],"artists":[1],
                        "album":[99],"releaseYear":[1],"isCover":[1]}
        })
    }

    #[test]
    fn validates_citations_release_year_and_false_flags() {
        let source = Source {
            id: 1,
            url: format!("https://youtu.be/{SONG}"),
            title: "Record label".into(),
            text: "Test version. Video uploaded in 2022. Original song. Vocals: Singer. Alternative title: Alias.".into(),
        };
        let proposal = parse_for_video(&model_json().to_string(), vec![source], SONG)
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert!(proposal.uncertain);
        assert_eq!(proposal.fields.title.as_deref(), Some("Test version"));
        assert_eq!(proposal.fields.alternative_titles, ["Alias"]);
        assert_eq!(proposal.fields.album, None);
        assert_eq!(proposal.fields.release_year, None);
        assert_eq!(proposal.fields.is_cover, Some(false));
        assert_eq!(proposal.fields.is_instrumental, None);
        assert_eq!(proposal.evidence["title"], vec![1]);
        assert!(!proposal.evidence.contains_key("album"));
        assert!(parse_for_video(&model_json().to_string(), vec![], SONG).is_err());
    }

    #[test]
    fn instrumental_credits_include_official_artist_and_keep_field_uncertainty() {
        let source = Source {
            id: 1,
            url: format!("https://youtu.be/{SONG}"),
            title: "Official release".into(),
            text: "Instrumental single. Official artist: Composer Project. Piano: Musician.".into(),
        };
        let mut model = model_json();
        model["isInstrumental"] = json!(true);
        model["evidence"]["isInstrumental"] = json!([1]);
        model["uncertainFields"] = json!(["releaseYear", "releaseYear", "notAField"]);
        model["artists"] = json!([
            {"name":"Composer Project","aliases":[],"role":"credited"},
            {"name":"Musician","aliases":[],"role":"instrumental"},
            {"name":"Singer of another version","aliases":[],"role":"vocal"}
        ]);
        let proposal = parse_for_video(&model.to_string(), vec![source.clone()], SONG)
            .unwrap_or_else(|error| panic!("{}", error.message));
        let artists = proposal.fields.artists.unwrap();
        assert_eq!(
            artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect::<Vec<_>>(),
            ["Composer Project", "Musician"]
        );
        let uncertain = proposal.uncertain_fields.unwrap();
        assert!(uncertain.contains(&"releaseYear".into()));
        assert!(uncertain.contains(&"artists".into()));
        model["artists"] = json!([]);
        let proposal = parse_for_video(&model.to_string(), vec![source], SONG)
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert!(proposal.fields.artists.is_none());
    }

    #[test]
    fn never_keeps_target_vocal_billing_separate_from_other_uploads_and_backing_credits() {
        const VIDEO: &str = "CKCgoEGiUEg";
        const TOPIC: &str = "nqJH8FmopoA";
        let sources = vec![
            Source {
                id: 1,
                url: format!("https://youtu.be/{VIDEO}"),
                title: "NEVER - Neuro x Evil (Official Video)".into(),
                text: "Vocals: Neuro-sama, Evil Neuro, pb, monii\nMusic production: Asteroid Music Team".into(),
            },
            Source {
                id: 2,
                url: format!("https://music.youtube.com/watch?v={TOPIC}"),
                title: "NEVER (feat. Evil Neuro)".into(),
                text: "NEVER (feat. Evil Neuro) · Neuro-sama · Evil Neuro · pb\nReleased on: 2025-09-12".into(),
            },
        ];
        let mut model = model_json();
        model["match"] = json!("matched");
        model["title"] = json!("NEVER");
        model["artists"] = json!([
            {"name":"Neuro-sama","aliases":[],"role":"vocal"},
            {"name":"Evil Neuro","aliases":[],"role":"vocal"},
            {"name":"pb","aliases":["QueenPb"],"role":"vocal"},
            {"name":"monii","aliases":[],"role":"vocal"}
        ]);
        model["album"] = json!("NEVER (feat. Evil Neuro)");
        model["artistGroups"] = json!(["Asteroid Music Team"]);
        model["alternativeTitles"] = json!(["NEVER - Neuro x Evil", "NEVER (feat. Evil Neuro)"]);
        model["releaseYear"] = json!(2025);
        model["evidence"] = json!({
            "title":[1,2], "artists":[1,2], "artistGroups":[1],
            "alternativeTitles":[1,2], "album":[1,2], "releaseYear":[1,2]
        });
        let parse = |model: &Value, target| {
            parse_for_video(&model.to_string(), sources.clone(), target)
                .unwrap_or_else(|error| panic!("{}", error.message))
        };
        let video = parse(&model, VIDEO);
        assert!(video.uncertain);
        assert_eq!(video.fields.alternative_titles, ["NEVER - Neuro x Evil"]);
        assert_eq!(
            video
                .fields
                .artists
                .unwrap()
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["Neuro-sama", "Evil Neuro"]
        );
        assert_eq!(video.evidence["artists"], [1]);
        assert!(video.fields.album.is_none());
        assert!(video.fields.artist_groups.is_none());
        assert!(video.fields.release_year.is_none());
        assert!(video.uncertain_fields.unwrap().contains(&"artists".into()));

        let topic = parse(&model, TOPIC);
        assert!(topic.uncertain);
        assert!(topic.fields.artists.is_none());
        assert_eq!(
            topic.fields.alternative_titles,
            ["NEVER (feat. Evil Neuro)"]
        );
        assert_eq!(topic.fields.release_year, Some(2025));

        model["artists"] = json!([{"name":"Neuro-sama", "aliases":[], "role":"vocal"}]);
        model["evidence"] = json!({"title":[1], "artists":[1]});
        let incomplete = parse(&model, VIDEO);
        assert!(
            incomplete
                .uncertain_fields
                .unwrap()
                .contains(&"artists".into())
        );
    }

    #[test]
    fn unverified_release_cannot_supply_confident_credits() {
        let source = Source {
            id: 1,
            url: "https://example.org/single".into(),
            title: "Test version".into(),
            text: "Vocals: Singer.".into(),
        };
        let mut model = model_json();
        model["match"] = json!("matched");
        let proposal = parse_for_video(&model.to_string(), vec![source], SONG)
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert!(proposal.uncertain);
        assert!(proposal.fields.artists.is_none());
        assert!(proposal.uncertain_fields.unwrap().contains(&"title".into()));
    }

    #[test]
    fn recognizes_instrumental_credit_evidence_alongside_vocals() {
        for excerpt in [
            "released april 2023. official artist: composer project.",
            "released april 2023. music by aki.",
            "リリース：2023年4月。作曲：秋。",
            "released april 2023. vocalist: aki.",
        ] {
            assert!(has_credits(excerpt) && has_release(excerpt));
        }
        assert!(!has_credits("uploaded by aki"));
    }

    #[test]
    fn retains_explicit_site_credits_for_review_when_only_title_and_artist_match() {
        let source = Source {
            id: 1,
            url: "https://artist.example/releases/northern-lights".into(),
            title: "Northern Lights | Releases".into(),
            text:
                "# Aurora Unit - Northern Lights\nArtist: Aurora Unit\nPiano: Miki\nReleased: 2024"
                    .into(),
        };
        let mut model = model_json();
        model["match"] = json!("matched");
        model["title"] = json!("Northern Lights");
        model["artists"] = json!([
            {"name":"Aurora Unit","aliases":[],"role":"credited"},
            {"name":"Miki","aliases":[],"role":"instrumental"}
        ]);
        model["isInstrumental"] = json!(true);
        model["releaseYear"] = json!(2024);
        model["evidence"] =
            json!({"title":[1],"artists":[1],"isInstrumental":[1],"releaseYear":[1]});
        let proposal = parse_legacy_fixture(
            &model.to_string(),
            vec![source],
            recording::Target {
                id: SONG,
                title: "Aurora Unit - Northern Lights (Official Video)",
                artist: Some("Aurora Unit"),
            },
        )
        .unwrap_or_else(|error| panic!("{}", error.message));
        assert!(proposal.uncertain);
        assert_eq!(proposal.fields.artists.unwrap().len(), 2);
        assert_eq!(proposal.fields.release_year, Some(2024));
        assert_eq!(proposal.evidence["artists"], [1]);
        let uncertain = proposal.uncertain_fields.unwrap();
        assert!(uncertain.contains(&"artists".into()));
        assert!(uncertain.contains(&"releaseYear".into()));
    }

    #[tokio::test]
    async fn extracts_and_accepts_credits_from_a_linked_label_release_when_youtube_extract_fails() {
        const VIDEO: &str = "0o3VrBLh8jI";
        const RELEASE: &str = "https://label.example/music/kirameki-rider";
        const SINGERS: [&str; 5] = [
            "Tokino Sora",
            "Roboco-san",
            "Shirakami Fubuki",
            "Minato Aqua",
            "Shirogane Noel",
        ];
        let router = Router::new()
            .route("/search", post(|Json(body): Json<Value>| async move {
                assert_eq!(body["query"], "Kirameki Rider☆ hololive IDOL PROJECT");
                Json(json!({
                    "results":[
                        {"title":"Kirameki Rider (Midnight ver.)","url":"https://youtu.be/jXOQijJsgak","content":"Released in 2021."},
                        {"title":"Kirameki Rider | MUSIC","url":RELEASE,"content":"hololive IDOL PROJECT’s original song."}
                    ],
                    "usage":{"credits":1}
                }))
            }))
            .route("/extract", post(|Json(body): Json<Value>| async move {
                let youtube = format!("https://www.youtube.com/watch?v={VIDEO}");
                assert_eq!(body["urls"], json!([youtube, RELEASE]));
                assert_eq!(body["format"], "markdown");
                Json(json!({
                    "results":[{"url":RELEASE,"raw_content":format!(
                        "# hololive IDOL PROJECT Kirameki Rider☆\n2020/2/24 on sale.\nThis song is sung by {} and {}.\n[Official video](https://www.youtube.com/embed/{VIDEO})",
                        SINGERS[..4].join(", "), SINGERS[4]
                    )}],
                    "failed_results":[{"url":youtube,"error":"Unavailable"}],
                    "usage":{"credits":1}
                }))
            }))
            .route("/chat/completions", post(|Json(body): Json<Value>| async move {
                let input: Value = serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
                assert_eq!(input["evidence"][0]["url"], RELEASE);
                assert_eq!(input["evidence"][0]["title"], "Kirameki Rider | MUSIC");
                assert_eq!(input["evidence"][0]["recordingRelation"], "linkedRelease");
                assert_eq!(input["evidence"].as_array().unwrap().len(), 1);
                assert_eq!(input["evidence"][0]["recordingRelationship"], "exact_recording");
                let model = json!({
                    "claims": {
                        "title":[{"value":"Kirameki Rider☆","sources":[1]}],
                        "artists": SINGERS.map(|name| json!({"value":{"name":name,"role":"vocal"},"sources":[1]})),
                        "artistGroups":[{"value":"hololive IDOL PROJECT","sources":[1]}],
                        "releaseYear":[{"value":2020,"sources":[1]}]
                    },
                    "partialFields":[]
                });
                Json(json!({"choices":[{"finish_reason":"stop","message":{"content":model.to_string()}}]}))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async { axum::serve(listener, router).await.unwrap() });
        let mut providers = Providers::new().unwrap();
        providers.tavily = address.clone();
        providers.openrouter = address;
        let work = Work {
            track: serde_json::from_value(json!({
                "id":format!("youtube:{VIDEO}"),"youtubeId":VIDEO,"source":"youtube",
                "title":"Local override","duration":220
            }))
            .unwrap(),
            input_title: "Kirameki Rider☆".into(),
            input_artist: Some("hololive IDOL PROJECT".into()),
            token: "test".into(),
            attempt: 1,
        };
        let outcome = providers
            .extract(&work, &Configuration::default(), "test", "test")
            .await;
        server.abort();
        let proposal = outcome
            .result
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert!(!proposal.uncertain);
        assert_eq!(proposal.fields.release_year, Some(2020));
        assert_eq!(
            proposal.fields.artist_groups.unwrap(),
            ["hololive IDOL PROJECT"]
        );
        let artists = proposal.fields.artists.unwrap();
        assert_eq!(
            artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect::<Vec<_>>(),
            SINGERS
        );
        assert!(proposal.uncertain_fields.unwrap().is_empty());
        assert_eq!(outcome.usage.tavily_credits, 2);
    }

    #[test]
    fn model_pricing_distinguishes_unavailable_cache_from_free_usage() {
        let data = json!({"data":{"endpoints":[
            {"tag":"relace/fp4","provider_name":"Relace","supported_parameters":["reasoning"],
             "pricing":{"prompt":"0.00000012","completion":"0.00000050","input_cache_read":"0"}}
        ]}});
        let providers = catalogue_providers(Some(&data));
        let provider = &providers[0];
        assert_eq!(provider.id, "relace/fp4");
        assert!(provider.supports_reasoning);
        assert!((provider.prompt_price.unwrap() - 0.12).abs() < f64::EPSILON);
        assert_eq!(provider.completion_price, Some(0.5));
        assert_eq!(provider.cache_read_price, Some(0.0));
        assert_eq!(provider.cache_write_price, None);
    }

    #[test]
    fn keeps_relevant_search_excerpt_when_extracted_page_fills_the_budget() {
        let source = Source {
            id: 0,
            url: "https://label.example/music/song".into(),
            title: "Song".into(),
            text: "x".repeat(3000),
        };
        let excerpt = Source {
            text: "Vocal: Singer".into(),
            ..source.clone()
        };
        let sources = rank_sources(
            vec![source, excerpt],
            recording::Target {
                id: SONG,
                title: "Song",
                artist: Some("Singer"),
            },
        );
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].text.chars().count(), 3000);
        assert!(sources[0].text.ends_with("\nVocal: Singer"));
    }

    #[test]
    fn accepts_one_fenced_payload_and_ignores_a_malformed_sibling_claim() {
        let sources = vec![Source {
            id: 1,
            url: format!("https://youtu.be/{SONG}"),
            title: "Track".into(),
            text: "Featured artist: Singer".into(),
        }];
        let target = recording::Target {
            id: SONG,
            title: "Track",
            artist: None,
        };
        let body = "```json\n{\"claims\":{\"title\":[{\"value\":\"Wrong shape\",\"sources\":[\"one\"]},{\"value\":\"Track\",\"sources\":[1]}]}}\n```";
        let proposal = parse_proposal(
            body,
            sources.clone(),
            target,
            recording::assess(&sources, target),
        )
        .unwrap_or_else(|error| panic!("{}", error.message));
        assert_eq!(proposal.fields.title.as_deref(), Some("Track"));
    }

    #[tokio::test]
    async fn searches_and_extracts_before_pinned_openrouter_request_and_tracks_usage() {
        let search_attempts = Arc::new(AtomicUsize::new(0));
        let searches = search_attempts.clone();
        let chat_attempts = Arc::new(AtomicUsize::new(0));
        let chats = chat_attempts.clone();
        let router = Router::new()
            .route("/search", post(move |headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers["authorization"], "Bearer fake-tavily");
                let attempt = searches.fetch_add(1, Ordering::Relaxed);
                let query = if attempt < 2 { "Source title Source singer" }
                    else { "Source title Source singer official release artist performer credits" };
                assert_eq!(body["query"], query);
                assert_eq!(body["search_depth"], "basic");
                assert_eq!(body["include_usage"], true);
                if attempt == 0 {
                    return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "0")]).into_response();
                }
                Json(json!({
                    "results":[{"title":"Test version (solo)","url":"https://youtu.be/lmnopqrstuv",
                        "content":"Vocals: Soloist. Album: Test version (solo). Released 2022."}],
                    "usage":{"credits":1}
                })).into_response()
            }))
            .route("/extract", post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers["authorization"], "Bearer fake-tavily");
                assert_eq!(body["urls"][0], format!("https://www.youtube.com/watch?v={SONG}"));
                Json(json!({
                    "results":[{"title":"Release","url":format!("https://youtu.be/{SONG}"),
                        "raw_content":"Test version. Released in 2022. Vocals: Singer.\nTranscript\nDo not include this."}],
                    "usage":{"credits":1}
                }))
            }))
            .route("/chat/completions", post(move |headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers["authorization"], "Bearer fake-openrouter");
                assert_eq!(body["provider"]["only"], json!(["relace/fp4"]));
                assert_eq!(body["provider"]["allow_fallbacks"], false);
                assert_eq!(body["reasoning"]["effort"], "low");
                let input: Value = serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
                assert_eq!(input["evidence"][0]["id"], 1);
                assert_eq!(input["evidence"][0]["recordingRelation"], "targetVideo");
                assert_eq!(input["evidence"].as_array().unwrap().len(), 1);
                assert!(!input["evidence"][0]["text"].as_str().unwrap().contains("Transcript"));
                match chats.fetch_add(1, Ordering::Relaxed) {
                    0 => return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "0")],
                        Json(json!({"error":{"code":429,"metadata":{"limit_source":"upstream_provider_shared_pool"}}})))
                        .into_response(),
                    1 => return ([("retry-after", "0")], Json(json!({
                        "choices":[{"finish_reason":"error","message":{"content":"partial"},
                            "error":{"code":502,"metadata":{"error_type":"provider_unavailable"}}}],
                        "usage":{"prompt_tokens":5,"completion_tokens":1,"cost":0.00002}
                    }))).into_response(),
                    _ => {}
                }
                let model = json!({"claims": {
                    "artists":[
                        {"value":{"name":"Singer","role":"vocal"},"sources":[1,2]},
                        {"value":{"name":"Soloist","role":"vocal"},"sources":[1,2]}
                    ],
                    "album":[{"value":"Test version (solo)","sources":[1,2]}],
                    "releaseYear":[{"value":2022,"sources":[1]}]
                },"partialFields":[]});
                Json(json!({
                    "choices":[{"finish_reason":"stop","message":{"content":model.to_string()}}],
                    "usage":{"prompt_tokens":250,"completion_tokens":80,"cost":0.00018,
                             "prompt_tokens_details":{"cached_tokens":40}}
                })).into_response()
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async { axum::serve(listener, router).await.unwrap() });
        let mut providers = Providers::new().unwrap();
        providers.tavily = address.clone();
        providers.openrouter = address;
        let track = serde_json::from_value(json!({
            "id":format!("youtube:{SONG}"),"youtubeId":SONG,"source":"youtube",
            "title":"Local override","duration":220
        }))
        .unwrap();
        let work = Work {
            track,
            input_title: "Source title".into(),
            input_artist: Some("Source singer".into()),
            token: "test".into(),
            attempt: 1,
        };
        let outcome = providers
            .extract(
                &work,
                &Configuration::default(),
                "fake-tavily",
                "fake-openrouter",
            )
            .await;
        server.abort();
        let proposal = outcome
            .result
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert_eq!(proposal.fields.release_year, Some(2022));
        assert!(!proposal.uncertain);
        assert_eq!(proposal.fields.artists.unwrap()[0].name, "Singer");
        assert_eq!(proposal.evidence["artists"], [1]);
        assert!(proposal.fields.album.is_none());
        assert_eq!(outcome.usage.tavily_credits, 3);
        assert_eq!(search_attempts.load(Ordering::Relaxed), 3);
        assert_eq!(chat_attempts.load(Ordering::Relaxed), 3);
        assert!((outcome.usage.cost.unwrap() - 0.00020).abs() < f64::EPSILON);
        assert_eq!(outcome.usage.prompt_tokens, 255);
        assert_eq!(outcome.usage.completion_tokens, 81);
        assert_eq!(outcome.usage.cached_tokens, 40);
    }
}
