//! YouTube text enrichment, model services, extraction jobs, and proposal review.
mod chatgpt;
mod commands;
mod credentials;
mod model_catalogue;
mod openai;
mod openrouter_catalogue;
mod provider_http;
mod providers;
mod review;
mod store;
mod worker;

pub use commands::*;
pub use model_catalogue::{OpenAiAuth, Service};
pub use store::*;
pub use worker::MetadataExtractor;

use crate::{catalogue::metadata::Fields, persistence::err};
use serde::{Deserialize, Serialize};

type Result<T> = std::result::Result<T, String>;

const CHANGED: &str = "metadata-manager-changed";
pub(crate) const JOB_SCHEMA: &str = include_str!("jobs.sql");
pub(crate) const ELIGIBILITY_TRIGGERS: &str = include_str!("eligibility.sql");

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub fields: Fields,
}
