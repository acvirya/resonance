use super::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    #[default]
    OpenRouter,
    OpenAi,
}

impl Service {
    fn prefix(self) -> &'static str {
        match self {
            Self::OpenRouter => "openrouter/",
            Self::OpenAi => "openai/openai/",
        }
    }

    pub(super) fn model_id(self, model: &str) -> String {
        format!("{}{model}", self.prefix())
    }

    pub(super) fn parse_model(id: &str) -> Result<(Self, &str)> {
        for service in [Self::OpenAi, Self::OpenRouter] {
            if let Some(model) = id
                .strip_prefix(service.prefix())
                .filter(|model| !model.is_empty())
            {
                return Ok((service, model));
            }
        }
        Err("Unknown metadata model service".into())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenAiAuth {
    #[default]
    ApiKey,
    ChatGpt,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) batch: bool,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Prices {
    pub(super) prompt_price: Option<f64>,
    pub(super) completion_price: Option<f64>,
    pub(super) cache_read_price: Option<f64>,
    pub(super) cache_write_price: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReasoningOptions {
    pub(super) efforts: Vec<String>,
    pub(super) default_effort: Option<String>,
    pub(super) default_enabled: Option<bool>,
    pub(super) mandatory: bool,
    pub(super) can_disable: bool,
    pub(super) max_budget: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) prices: Prices,
    pub(super) max_completion_tokens: Option<u64>,
    pub(super) reasoning: ReasoningOptions,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_distinct_namespaces_and_defaults_old_configuration() {
        for (service, slug, id) in [
            (
                Service::OpenRouter,
                "openai/gpt-oss-20b",
                "openrouter/openai/gpt-oss-20b",
            ),
            (Service::OpenAi, "gpt-6.2-sol", "openai/openai/gpt-6.2-sol"),
        ] {
            assert_eq!(service.model_id(slug), id);
            assert_eq!(Service::parse_model(id).unwrap(), (service, slug));
        }
        assert!(Service::parse_model("openai/gpt-oss-20b").is_err());
        assert!(Service::parse_model("openrouter/").is_err());
        let old: crate::llm_metadata::Configuration = serde_json::from_value(serde_json::json!({
            "autoExtract": false, "model":"openai/gpt-oss-20b", "provider":"akashml", "reasoning":"low"
        })).unwrap();
        assert_eq!(old.service, Service::OpenRouter);
        assert_eq!(old.open_ai_auth, OpenAiAuth::ApiKey);
    }
}
