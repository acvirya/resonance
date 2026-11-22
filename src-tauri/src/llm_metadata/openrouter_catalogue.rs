use super::{Configuration, Failure, provider_http};
use reqwest::Client;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};

type Result<T> = std::result::Result<T, Failure>;
const TTL: Duration = Duration::from_secs(600);
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Clone, Default)]
pub(super) struct Catalogue(Arc<Cache>);

#[derive(Default)]
struct Cache {
    models: Mutex<Option<Snapshot<Vec<Model>>>>,
    endpoints: RwLock<HashMap<String, Snapshot<Vec<Endpoint>>>>,
}

struct Snapshot<T> {
    value: T,
    fetched: Instant,
}

impl<T> Snapshot<T> {
    fn new(value: T) -> Self {
        Self {
            value,
            fetched: Instant::now(),
        }
    }

    fn fresh(&self) -> bool {
        self.fetched.elapsed() < TTL
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    id: String,
    name: String,
    batch: bool,
    #[serde(skip)]
    prices: Prices,
    #[serde(skip)]
    reasoning: ModelReasoning,
    #[serde(skip)]
    max_tokens: Option<u64>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Prices {
    prompt_price: Option<f64>,
    completion_price: Option<f64>,
    cache_read_price: Option<f64>,
    cache_write_price: Option<f64>,
}

#[derive(Clone, Default)]
struct ModelReasoning {
    efforts: Vec<String>,
    default_effort: Option<String>,
    default_enabled: Option<bool>,
    mandatory: bool,
    budget: bool,
}

#[derive(Clone)]
struct Endpoint {
    id: String,
    name: String,
    prices: Prices,
    max_tokens: Option<u64>,
    parameters: Vec<String>,
}

impl Endpoint {
    fn supports(&self, parameter: &str) -> bool {
        self.parameters.iter().any(|item| item == parameter)
    }

    fn reasoning(&self) -> bool {
        self.supports("reasoning") || self.supports("reasoning_effort")
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningOptions {
    efforts: Vec<String>,
    default_effort: Option<String>,
    default_enabled: Option<bool>,
    mandatory: bool,
    can_disable: bool,
    max_budget: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    id: String,
    name: String,
    prices: Prices,
    max_completion_tokens: Option<u64>,
    reasoning: ReasoningOptions,
}

pub(super) struct RequestSettings {
    pub reasoning: Option<Value>,
    pub max_tokens: u64,
    pub format: ResponseFormat,
    pub batch: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum ResponseFormat {
    Prompt,
    JsonObject,
    JsonSchema,
}

impl Catalogue {
    pub(super) async fn models(
        &self,
        client: &Client,
        base: &str,
        refresh: bool,
    ) -> Result<Vec<Model>> {
        let mut cache = self.0.models.lock().await;
        if let Some(snapshot) = cache
            .as_ref()
            .filter(|snapshot| !refresh && snapshot.fresh())
        {
            return Ok(snapshot.value.clone());
        }
        let response = get(client.get(format!(
            "{base}/models?input_modalities=text&output_modalities=text"
        )))
        .await?;
        let models = response["data"].as_array().ok_or_else(bad_catalogue)?;
        let mut models: Vec<_> = models.iter().filter_map(parse_model).collect();
        if models.is_empty() {
            return Err(bad_catalogue());
        }
        models.sort_by_cached_key(|model| (model.name.to_lowercase(), model.id.clone()));
        *cache = Some(Snapshot::new(models.clone()));
        Ok(models)
    }

    async fn details(
        &self,
        client: &Client,
        base: &str,
        id: &str,
        refresh: bool,
    ) -> Result<(Model, Vec<Endpoint>)> {
        let model = self.models(client, base, false).await?.into_iter().find(|model| model.id == id)
            .ok_or_else(|| Failure::paused("This model is unavailable for text extraction. Choose another model in Metadata Manager.".into()))?;
        if let Some(snapshot) = self
            .0
            .endpoints
            .read()
            .await
            .get(id)
            .filter(|snapshot| !refresh && snapshot.fresh())
        {
            return Ok((model, snapshot.value.clone()));
        }
        let response = get(client.get(format!("{base}/models/{id}/endpoints"))).await?;
        let endpoints = parse_endpoints(
            response
                .pointer("/data/endpoints")
                .and_then(Value::as_array)
                .ok_or_else(bad_catalogue)?,
        );
        let mut cache = self.0.endpoints.write().await;
        cache.retain(|_, snapshot| snapshot.fresh());
        cache.insert(id.into(), Snapshot::new(endpoints.clone()));
        Ok((model, endpoints))
    }

    pub(super) async fn routes(
        &self,
        client: &Client,
        base: &str,
        id: &str,
        refresh: bool,
    ) -> Result<Vec<Route>> {
        let (model, endpoints) = self.details(client, base, id, refresh).await?;
        let mut routes = vec![automatic_route(&model, &endpoints)];
        routes.extend(
            endpoints
                .iter()
                .map(|endpoint| endpoint_route(&model, endpoint)),
        );
        Ok(routes)
    }

    pub(super) async fn request_settings(
        &self,
        client: &Client,
        base: &str,
        config: &Configuration,
    ) -> Result<RequestSettings> {
        let (model, endpoints) = self.details(client, base, &config.model, false).await?;
        request_settings(&model, &endpoints, config)
    }
}

async fn get(request: reqwest::RequestBuilder) -> Result<Value> {
    provider_http::catalogue_request(request.timeout(Duration::from_secs(12))).await
}

fn bad_catalogue() -> Failure {
    Failure::transient(
        "Could not read the OpenRouter catalogue. Try reloading.".into(),
        None,
    )
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn includes(value: &Value, text: &str) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == text))
}

fn usable_id(id: &str) -> bool {
    id.len() <= 256
        && id.split_once('/').is_some_and(|(author, slug)| {
            let author = author.strip_prefix('~').unwrap_or(author);
            [author, slug].into_iter().all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-:".contains(&byte))
            })
        })
}

fn parse_model(value: &Value) -> Option<Model> {
    let id = value["id"].as_str()?;
    let batch = id.ends_with(":batch") && includes(&value["endpoints"], "/api/v1/batches");
    if !usable_id(id)
        || !includes(&value["architecture"]["input_modalities"], "text")
        || !includes(&value["architecture"]["output_modalities"], "text")
        || (!batch && !includes(&value["endpoints"], "/api/v1/chat/completions"))
    {
        return None;
    }
    Some(Model {
        id: id.into(),
        name: value["name"].as_str().unwrap_or(id).into(),
        batch,
        prices: Prices::read(&value["pricing"]),
        reasoning: ModelReasoning::read(&value["reasoning"]),
        max_tokens: token_limit(&value["top_provider"]["max_completion_tokens"]),
    })
}

fn token_limit(value: &Value) -> Option<u64> {
    value.as_u64().filter(|limit| *limit > 0)
}

impl Prices {
    fn read(pricing: &Value) -> Self {
        let price = |key: &str| {
            pricing[key]
                .as_str()
                .and_then(|value| value.parse::<f64>().ok())
                .or_else(|| pricing[key].as_f64())
                .map(|value| value * 1_000_000.0)
                .filter(|value| value.is_finite() && *value >= 0.0)
        };
        Self {
            prompt_price: price("prompt"),
            completion_price: price("completion"),
            cache_read_price: price("input_cache_read"),
            cache_write_price: price("input_cache_write"),
        }
    }
}

impl ModelReasoning {
    fn read(value: &Value) -> Self {
        let efforts = match value.get("supported_efforts") {
            Some(Value::Null) => EFFORTS.iter().map(|effort| (*effort).to_owned()).collect(),
            Some(efforts) => strings(efforts),
            None => Vec::new(),
        };
        Self {
            efforts,
            default_effort: value["default_effort"].as_str().map(str::to_owned),
            default_enabled: value["default_enabled"].as_bool(),
            mandatory: value["mandatory"].as_bool().unwrap_or(false),
            budget: value["supports_max_tokens"].as_bool().unwrap_or(false),
        }
    }

    fn options(&self, supported: bool, budget_limit: Option<u64>) -> ReasoningOptions {
        ReasoningOptions {
            efforts: EFFORTS[1..]
                .iter()
                .filter(|&&effort| supported && self.efforts.iter().any(|item| item == effort))
                .map(|effort| (*effort).to_owned())
                .collect(),
            default_effort: self.default_effort.clone().filter(|_| supported),
            default_enabled: self.default_enabled.filter(|_| supported),
            mandatory: supported && self.mandatory,
            can_disable: supported
                && !self.mandatory
                && (!self.efforts.is_empty() || self.budget || self.default_enabled.is_some()),
            max_budget: budget_limit.filter(|_| self.budget),
        }
    }
}

fn parse_endpoints(values: &[Value]) -> Vec<Endpoint> {
    let mut unique = HashMap::new();
    for value in values {
        let Some(tag) = value["tag"].as_str().filter(|tag| !tag.is_empty()) else {
            continue;
        };
        let id = tag.to_owned();
        let name = value["provider_name"].as_str().unwrap_or(tag);
        let name = tag.split_once('/').map_or_else(
            || name.to_owned(),
            |(_, variant)| format!("{name} · {variant}"),
        );
        let endpoint = Endpoint {
            id: id.clone(),
            name,
            prices: Prices::read(&value["pricing"]),
            max_tokens: token_limit(&value["max_completion_tokens"]),
            parameters: strings(&value["supported_parameters"]),
        };
        // The API can return multiple service tiers with one routing tag. Use standard pricing.
        if value["service_tier"].is_null() || value["service_tier"] == "standard" {
            unique.insert(id, endpoint);
        } else {
            unique.entry(id).or_insert(endpoint);
        }
    }
    let mut endpoints: Vec<_> = unique.into_values().collect();
    endpoints.sort_by_cached_key(|endpoint| (endpoint.name.to_lowercase(), endpoint.id.clone()));
    endpoints
}

fn endpoint_route(model: &Model, endpoint: &Endpoint) -> Route {
    Route {
        id: endpoint.id.clone(),
        name: endpoint.name.clone(),
        prices: endpoint.prices.clone(),
        max_completion_tokens: endpoint.max_tokens,
        reasoning: model.reasoning.options(
            endpoint.reasoning(),
            maximum_budget(std::slice::from_ref(endpoint), model),
        ),
    }
}

fn automatic_route(model: &Model, endpoints: &[Endpoint]) -> Route {
    // The latest-model aliases publish model capabilities without concrete endpoints.
    let alias = model.id.starts_with('~') && endpoints.is_empty();
    let reasoning_supported = if alias {
        true
    } else if model.batch {
        !endpoints.is_empty() && endpoints.iter().all(Endpoint::reasoning)
    } else {
        endpoints.iter().any(Endpoint::reasoning)
    };
    let budget_limit = if alias {
        budget_limit(model.max_tokens.unwrap_or(OUTPUT_CAP))
    } else if model.batch
        && endpoints
            .iter()
            .any(|endpoint| !endpoint.supports("reasoning"))
    {
        None
    } else {
        maximum_budget(endpoints, model)
    };
    Route {
        id: String::new(),
        name: "Automatic (OpenRouter)".into(),
        prices: model.prices.clone(),
        max_completion_tokens: None,
        reasoning: model.reasoning.options(reasoning_supported, budget_limit),
    }
}

const OUTPUT_CAP: u64 = 16_384;
const MIN_BUDGET: u64 = 1024;

fn maximum_budget(endpoints: &[Endpoint], model: &Model) -> Option<u64> {
    endpoints
        .iter()
        .filter(|endpoint| endpoint.supports("reasoning"))
        .map(|endpoint| {
            endpoint
                .max_tokens
                .or(model.max_tokens)
                .unwrap_or(OUTPUT_CAP)
        })
        .min()
        .and_then(budget_limit)
}

fn budget_limit(completion_limit: u64) -> Option<u64> {
    let limit = OUTPUT_CAP.min(completion_limit).saturating_sub(1);
    (limit >= MIN_BUDGET).then_some(limit)
}

fn request_settings(
    model: &Model,
    endpoints: &[Endpoint],
    config: &Configuration,
) -> Result<RequestSettings> {
    let (route, eligible) = if config.provider.is_empty() {
        (automatic_route(model, endpoints), endpoints)
    } else {
        let endpoint = endpoints.iter().find(|endpoint| endpoint.id == config.provider)
            .ok_or_else(|| Failure::paused("The selected provider is no longer available. Choose another provider in Metadata Manager.".into()))?;
        (
            endpoint_route(model, endpoint),
            std::slice::from_ref(endpoint),
        )
    };
    let budget = config
        .reasoning
        .strip_prefix("budget:")
        .and_then(|value| value.parse::<u64>().ok());
    let reasoning = match config.reasoning.as_str() {
        "default" => None,
        "off" if route.reasoning.can_disable => Some(if model.reasoning.efforts.iter().any(|effort| effort == "none") {
            json!({"effort":"none","exclude":true})
        } else {
            json!({"enabled":false,"exclude":true})
        }),
        _ if budget.is_some_and(|tokens| route.reasoning.max_budget.is_some_and(|max| (MIN_BUDGET..=max).contains(&tokens))) =>
            Some(json!({"max_tokens":budget,"exclude":true})),
        effort if route.reasoning.efforts.iter().any(|value| value == effort) => Some(json!({"effort":effort,"exclude":true})),
        _ => return Err(Failure::paused("This model and provider do not support the selected reasoning setting. Check Metadata Manager.".into())),
    };
    if model.batch
        && config.provider.is_empty()
        && reasoning.is_some()
        && eligible.iter().any(|endpoint| {
            if budget.is_some() {
                !endpoint.supports("reasoning")
            } else {
                !endpoint.reasoning()
            }
        })
    {
        return Err(Failure::paused(
            "Choose a batch provider that supports this reasoning setting.".into(),
        ));
    }
    let mut any = false;
    let mut structured = true;
    let mut json_object = true;
    let mut limit: Option<u64> = None;
    for endpoint in eligible.iter().filter(|endpoint| {
        if budget.is_some() {
            endpoint.supports("reasoning")
        } else {
            reasoning.is_none() || endpoint.reasoning()
        }
    }) {
        any = true;
        structured &= endpoint.supports("structured_outputs");
        json_object &= endpoint.supports("response_format");
        if let Some(endpoint_limit) = endpoint.max_tokens {
            limit = Some(limit.map_or(endpoint_limit, |current| current.min(endpoint_limit)));
        }
    }
    let format = if any && structured {
        ResponseFormat::JsonSchema
    } else if any && json_object {
        ResponseFormat::JsonObject
    } else {
        ResponseFormat::Prompt
    };
    Ok(RequestSettings {
        reasoning,
        max_tokens: OUTPUT_CAP.min(limit.or(model.max_tokens).unwrap_or(OUTPUT_CAP)),
        format,
        batch: model.batch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(reasoning: Value) -> Model {
        parse_model(&json!({
            "id":"vendor/model:free", "name":"Fixture",
            "architecture":{"input_modalities":["image","text"],"output_modalities":["text"]},
            "endpoints":["/api/v1/chat/completions"],
            "pricing":{"prompt":"0","completion":"0.0000005","input_cache_read":null},
            "reasoning":reasoning
        }))
        .unwrap()
    }

    #[test]
    fn validates_modality_and_public_model_paths() {
        assert!(parse_model(&json!({
            "id":"vendor/model:batch", "architecture":{"input_modalities":["text"],"output_modalities":["text"]},
            "endpoints":["/api/v1/batches"]
        })).unwrap().batch);
        assert!(!usable_id("vendor/../model"));
        assert!(!usable_id("vendor/model?x=1"));
        assert!(!usable_id("~~vendor/model-latest"));
        assert!(!usable_id("~../model-latest"));
        assert_eq!(fixture(Value::Null).prices.prompt_price, Some(0.0));
        assert_eq!(fixture(Value::Null).prices.completion_price, Some(0.5));
        assert_eq!(fixture(Value::Null).prices.cache_read_price, None);
        assert!(parse_model(&json!({
            "id":"vendor/image", "architecture":{"input_modalities":["text"],"output_modalities":["image"]},
            "endpoints":["/api/v1/chat/completions"]
        })).is_none());
    }

    #[test]
    fn latest_alias_uses_published_reasoning_without_pinnable_endpoints() {
        let model = parse_model(&json!({
            "id":"~vendor/model-latest", "architecture":{"input_modalities":["text"],"output_modalities":["text"]},
            "endpoints":["/api/v1/chat/completions"],
            "reasoning":{"mandatory":true,"supported_efforts":["low","high"],"supports_max_tokens":true},
            "top_provider":{"max_completion_tokens":8192}
        })).unwrap();
        let route = automatic_route(&model, &[]);
        assert!(route.reasoning.mandatory);
        assert!(!route.reasoning.can_disable);
        assert_eq!(route.reasoning.efforts, ["low", "high"]);
        assert_eq!(route.reasoning.max_budget, Some(8191));
        let mut config = Configuration {
            model: model.id.clone(),
            provider: String::new(),
            reasoning: "high".into(),
            ..Default::default()
        };
        let settings =
            request_settings(&model, &[], &config).unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(settings.max_tokens, 8192);
        assert_eq!(settings.reasoning.unwrap()["effort"], "high");
        config.provider = "example".into();
        assert!(request_settings(&model, &[], &config).is_err());
    }

    #[test]
    fn pins_exact_endpoints_and_enforces_their_capabilities() {
        let model = fixture(
            json!({"supported_efforts":["low","high"],"mandatory":true,"supports_max_tokens":true}),
        );
        let endpoints = parse_endpoints(&[
            json!({"tag":"fixture/fp4","supported_parameters":["reasoning","structured_outputs"],"max_completion_tokens":8192}),
            json!({"tag":"fixture/plain","supported_parameters":[]}),
        ]);
        let mut config = Configuration {
            provider: "fixture/fp4".into(),
            reasoning: "high".into(),
            ..Configuration::default()
        };
        let pinned = request_settings(&model, &endpoints, &config)
            .unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(pinned.format, ResponseFormat::JsonSchema);
        assert_eq!(pinned.max_tokens, 8192);
        assert_eq!(pinned.reasoning.unwrap()["effort"], "high");
        for setting in ["off", "medium", "budget:8192", "budget:500"] {
            config.reasoning = setting.into();
            assert!(request_settings(&model, &endpoints, &config).is_err());
        }
        config.reasoning = "budget:2048".into();
        assert_eq!(
            request_settings(&model, &endpoints, &config)
                .ok()
                .unwrap()
                .reasoning
                .unwrap()["max_tokens"],
            2048
        );
        for provider in ["fixture", "fixture/plain"] {
            config.provider = provider.into();
            assert!(request_settings(&model, &endpoints, &config).is_err());
        }
        config.provider.clear();
        config.reasoning = "default".into();
        assert_eq!(
            request_settings(&model, &endpoints, &config)
                .ok()
                .unwrap()
                .format,
            ResponseFormat::Prompt
        );
    }

    #[test]
    fn distinguishes_unrestricted_efforts_from_missing_reasoning() {
        let model = fixture(json!({"supported_efforts": null, "default_enabled":false}));
        let endpoints = parse_endpoints(&[
            json!({"tag":"fixture","supported_parameters":["reasoning","response_format"]}),
        ]);
        let config = Configuration {
            reasoning: "off".into(),
            ..Configuration::default()
        };
        let request = request_settings(&model, &endpoints, &config).ok().unwrap();
        assert_eq!(request.reasoning.unwrap()["effort"], "none");
        assert_eq!(request.format, ResponseFormat::JsonObject);
        assert!(request_settings(&fixture(Value::Null), &endpoints, &config).is_err());
    }
}
