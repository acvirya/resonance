use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const VERSION: u8 = 1;
pub(super) const MAX_BODY: usize = 4 * 1024 * 1024;
pub(super) const MAX_PATCHES: usize = 1024;
pub(super) type Clock = BTreeMap<String, i64>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entity {
    pub kind: String,
    pub entity: String,
    pub item: String,
}

impl Entity {
    pub fn new(kind: &str, entity: &str, item: &str) -> Self {
        Self {
            kind: kind.into(),
            entity: entity.into(),
            item: item.into(),
        }
    }

    pub fn validate(&self) -> bool {
        let playlist = |id: &str| !id.is_empty() && id.len() <= 200;
        let video = |id: &str| crate::models::validate_youtube_id(id).is_ok();
        match self.kind.as_str() {
            "track" => self.item.is_empty() && video(&self.entity),
            "playlist" => self.item.is_empty() && playlist(&self.entity),
            "member" => playlist(&self.entity) && video(&self.item),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Field {
    pub value: Value,
    #[serde(default)]
    pub scope: Vec<String>,
    #[serde(default)]
    pub manual: bool,
}

impl Field {
    #[cfg(test)]
    pub fn new(value: Value) -> Self {
        Self {
            value,
            scope: Vec::new(),
            manual: false,
        }
    }

    fn valid_value(&self, key: &Entity, field: &str) -> bool {
        let text = |value: &Value, max| value.as_str().is_some_and(|s| s.chars().count() <= max);
        match (key.kind.as_str(), field) {
            ("track" | "playlist", "exists") => {
                self.value.is_null() || self.value.as_str().is_some_and(device_id)
            }
            ("track", "source") => {
                self.value.get("youtubeId").and_then(Value::as_str) == Some(&key.entity)
                    && self.value.get("metadata").is_none()
                    && serde_json::from_value::<crate::models::Track>(self.value.clone()).is_ok()
            }
            ("track", "titles") => self.value.as_array().is_some_and(|values| {
                values.len() <= 32
                    && values
                        .iter()
                        .all(|v| text(&v["name"], 300) && text(&v["textLanguage"], 64))
            }),
            ("track", "artists") => self
                .value
                .as_array()
                .is_some_and(|values| values.len() <= 32 && values.iter().all(|v| text(v, 200))),
            ("track", "context") => self.value.is_null() || text(&self.value, 4000),
            ("track", "album") => self.value.is_null() || text(&self.value, 300),
            ("track", "extraction") => self.value.is_null() || text(&self.value, 160),
            ("track", "favorite") | ("playlist", "pinned") => self.value.is_boolean(),
            ("track", "added") => self.value.as_i64().is_some_and(|n| n >= 0),
            ("playlist", "name") => self
                .value
                .as_str()
                .is_some_and(crate::catalogue::backup::valid_playlist_name),
            ("playlist", "cover") => crate::catalogue::backup::valid_cover(
                (!self.value.is_null()).then_some(&self.value),
            ),
            ("member", "position") => self.value.is_null() || self.value.as_i64().is_some(),
            _ => false,
        }
    }

    fn validate(&self, key: &Entity, field: &str) -> bool {
        let scope = match field {
            "exists" => 0,
            "position" => 2,
            _ => 1,
        };
        self.valid_value(key, field)
            && self.scope.len() == scope
            && self.scope.iter().all(|s| device_id(s))
            && (!self.manual
                || key.kind == "track"
                    && matches!(field, "titles" | "artists" | "context" | "album"))
    }
}

pub(crate) fn validate_track_metadata(track: &crate::models::Track) -> bool {
    let key = Entity::new("track", track.youtube_id.as_deref().unwrap_or_default(), "");
    let (_, fields) = crate::catalogue::metadata::sync_fields(track);
    fields.into_iter().all(|(name, value, manual)| {
        Field {
            value,
            manual,
            scope: Vec::new(),
        }
        .valid_value(&key, name)
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Claim {
    pub device: String,
    pub seq: i64,
    pub field: Field,
}

pub(super) fn device_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn validate_clock(clock: &Clock) -> bool {
    clock.len() <= 128
        && clock
            .iter()
            .all(|(device, seq)| device_id(device) && *seq > 0)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
    pub key: Entity,
    pub field: String,
    pub data: Field,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Packet {
    pub version: u8,
    pub device: String,
    pub seq: i64,
    pub seen: Clock,
    pub patches: Vec<Patch>,
}

impl Packet {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION
            || !device_id(&self.device)
            || self.seq <= 0
            || self.seen.get(&self.device).copied().unwrap_or(0) != self.seq - 1
            || !validate_clock(&self.seen)
            || self.patches.is_empty()
            || self.patches.len() > MAX_PATCHES
        {
            return Err("Invalid catalogue sync batch header.".into());
        }
        let mut keys = BTreeSet::new();
        for patch in &self.patches {
            if !patch.key.validate()
                || !patch.data.validate(&patch.key, &patch.field)
                || !keys.insert((&patch.key, &patch.field))
            {
                return Err("Invalid catalogue sync field or duplicate field.".into());
            }
        }
        Ok(())
    }

    pub fn ready(&self, progress: &Clock) -> bool {
        progress
            .get(&self.device)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            == Some(self.seq)
            && self
                .seen
                .iter()
                .all(|(device, seq)| progress.get(device).unwrap_or(&0) >= seq)
    }
}

/// A multi-value register. Causally superseded claims leave the register. Keeping the
/// concurrent claims makes the projection and conflict list independent of delivery order.
pub(super) fn merge(claims: &mut Vec<Claim>, packet: &Packet, data: &Field) {
    claims.retain(|c| packet.seen.get(&c.device).unwrap_or(&0) < &c.seq);
    claims.push(Claim {
        device: packet.device.clone(),
        seq: packet.seq,
        field: data.clone(),
    });
    claims.sort_unstable_by(|a, b| (&a.device, a.seq).cmp(&(&b.device, b.seq)));
}

pub(super) fn winner<'a>(
    field: &str,
    claims: impl Iterator<Item = &'a Claim>,
) -> Option<&'a Claim> {
    claims.max_by_key(|claim| {
        let remove = matches!(field, "exists" | "position") && claim.field.value.is_null();
        let music = field == "source" && claim.field.value["musicMetadata"] == true;
        (remove, claim.field.manual, music, &claim.device, claim.seq)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn packet(device: char, seq: i64, seen: Clock) -> Packet {
        Packet {
            version: VERSION,
            device: device.to_string().repeat(32),
            seq,
            seen,
            patches: vec![],
        }
    }

    #[test]
    fn playlist_names_must_be_portable() {
        let key = Entity::new("playlist", "p", "");
        assert!(!Field::new(json!("  ")).valid_value(&key, "name"));
        assert!(Field::new(json!("🎵".repeat(1024))).valid_value(&key, "name"));
        assert!(!Field::new(json!("a".repeat(1025))).valid_value(&key, "name"));
    }

    #[test]
    fn independent_fields_keep_manual_conflicts_and_converge_in_either_order() {
        let a = packet('a', 1, Clock::new());
        let b = packet('b', 1, Clock::new());
        let mut manual = Field::new(json!("manual"));
        manual.manual = true;
        let ai = Field::new(json!("AI"));
        let mut left = Vec::new();
        merge(&mut left, &a, &manual);
        merge(&mut left, &b, &ai);
        let mut right = Vec::new();
        merge(&mut right, &b, &ai);
        merge(&mut right, &a, &manual);
        assert_eq!(left, right);
        assert_eq!(winner("album", left.iter()).unwrap().field, manual);
        let resolved = packet('a', 2, Clock::from([(a.device, 1), (b.device, 1)]));
        merge(&mut left, &resolved, &ai);
        assert_eq!(left.len(), 1);
        assert_eq!(winner("album", left.iter()).unwrap().field, ai);
    }

    #[test]
    fn concurrent_remove_wins_until_a_causal_readd() {
        let a = packet('a', 1, Clock::new());
        let b = packet('b', 1, Clock::new());
        let mut claims = Vec::new();
        let add = Field::new(json!("c".repeat(32)));
        merge(&mut claims, &a, &add);
        merge(&mut claims, &b, &Field::new(Value::Null));
        assert_eq!(
            winner("exists", claims.iter()).unwrap().field.value,
            Value::Null
        );
        let c = packet('a', 2, Clock::from([(a.device, 1), (b.device, 1)]));
        merge(&mut claims, &c, &add);
        assert_eq!(winner("exists", claims.iter()).unwrap().field, add);
    }
}
