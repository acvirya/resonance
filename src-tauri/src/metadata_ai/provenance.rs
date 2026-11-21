use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Title,
    AlternativeTitles,
    VersionLabel,
    Artists,
    ArtistGroups,
    Album,
    ReleaseType,
    AlternativeAlbumTitles,
    ReleaseYear,
    IsCover,
    IsInstrumental,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Verified,
    Tentative,
    Conflicting,
    Missing,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AliasClaim {
    pub value: String,
    pub status: Status,
    pub sources: Vec<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub value: Value,
    pub status: Status,
    pub sources: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opposing_sources: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<AliasClaim>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FieldEvidence {
    pub status: Status,
    pub partial: bool,
    pub claims: Vec<Claim>,
}

pub type Provenance = BTreeMap<Field, FieldEvidence>;
