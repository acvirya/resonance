use serde_json::{Map, Value};

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
const REPEAT: &[&str] = &["off", "one", "all"];

#[derive(Clone, Copy)]
enum Field {
    Id,
    NullableId,
    YoutubeId,
    Integer,
    NullableInteger,
    Boolean,
    Choice(&'static [&'static str]),
}

impl Field {
    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Id => value.as_str().is_some_and(|id| {
                !id.is_empty()
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-'))
            }),
            Self::NullableId => value.is_null() || Self::Id.accepts(value),
            Self::YoutubeId => value
                .as_str()
                .is_some_and(|id| crate::models::validate_youtube_id(id).is_ok()),
            Self::Integer => value
                .as_u64()
                .is_some_and(|value| value <= MAX_SAFE_INTEGER),
            Self::NullableInteger => value.is_null() || Self::Integer.accepts(value),
            Self::Boolean => value.is_boolean(),
            Self::Choice(choices) => value
                .as_str()
                .is_some_and(|choice| choices.contains(&choice)),
        }
    }
}

type Rule<'a> = (&'a str, Field);
fn fields(payload: &Map<String, Value>, rules: &[Rule<'_>]) -> bool {
    rules
        .iter()
        .all(|(name, rule)| payload.get(*name).is_some_and(|value| rule.accepts(value)))
}

pub(super) fn valid(kind: &str, value: &Value) -> bool {
    validate(kind, value, false)
}

pub(super) fn valid_recovery(event: &super::Event) -> bool {
    event.event_type == "playback_end"
        && event.origin == "automatic"
        && event.payload["playbackSessionId"]
            .as_str()
            .is_some_and(|session| event.event_id == format!("recovered-{session}"))
        && validate(&event.event_type, &event.payload, true)
}

fn validate(kind: &str, value: &Value, recovery: bool) -> bool {
    use Field::*;
    let Some(payload) = value.as_object() else {
        return false;
    };
    let track = [("youtubeId", YoutubeId), ("queueEntryId", Id)];
    let candidate = [("youtubeId", YoutubeId), ("queueEntryId", NullableId)];
    let (identity, specific): (&[Rule<'_>], &[Rule<'_>]) = match kind {
        "playback_start" => (
            &track,
            &[
                ("playbackSessionId", Id),
                ("startPositionMs", Integer),
                ("durationMs", NullableInteger),
                (
                    "trigger",
                    Choice(&[
                        "direct_play",
                        "next",
                        "previous",
                        "repeat",
                        "up_next",
                        "session_restore",
                        "playlist",
                        "queue",
                        "retry",
                    ]),
                ),
            ],
        ),
        "playback_end" if recovery => (
            &track,
            &[
                ("playbackSessionId", Id),
                ("endPositionMs", Integer),
                ("playedMs", Integer),
                (
                    "reason",
                    Choice(&["interrupted", "renderer_restarted", "app_closed"]),
                ),
                ("positionEstimated", Boolean),
            ],
        ),
        "playback_end" => (
            &track,
            &[
                ("playbackSessionId", Id),
                ("endPositionMs", Integer),
                ("playedMs", Integer),
                (
                    "reason",
                    Choice(&["completed", "skipped", "stopped", "error"]),
                ),
            ],
        ),
        "playback_skip" => (
            &candidate,
            &[
                ("playbackSessionId", NullableId),
                ("positionMs", NullableInteger),
                (
                    "reason",
                    Choice(&[
                        "direct_play",
                        "manual_next",
                        "previous",
                        "queue_removed",
                        "offline_unavailable",
                        "source_unavailable",
                        "playback_error",
                    ]),
                ),
            ],
        ),
        "queue_reset" => (&[], &[("reason", Choice(&["cleared", "replaced"]))]),
        "queue_add" => (
            &track,
            &[
                ("index", Integer),
                (
                    "source",
                    Choice(&[
                        "direct_play",
                        "queue_next",
                        "queue_last",
                        "playlist",
                        "up_next",
                        "undo",
                    ]),
                ),
            ],
        ),
        "queue_remove" => (&track, &[("previousIndex", Integer)]),
        "queue_reorder" => (&track, &[("fromIndex", Integer), ("toIndex", Integer)]),
        "queue_repeat_toggle" => (
            &[],
            &[("fromMode", Choice(REPEAT)), ("toMode", Choice(REPEAT))],
        ),
        "queue_shuffle_toggle" => (&[], &[("fromEnabled", Boolean), ("toEnabled", Boolean)]),
        _ => return false,
    };
    let intent = payload.get("intent");
    let valid_intent = match (kind, payload.get("source").and_then(Value::as_str), intent) {
        (_, _, None) => true,
        ("queue_add", Some("up_next"), Some(value)) => {
            Choice(&["autoplay", "suggestion"]).accepts(value)
        }
        ("queue_add", Some("playlist" | "undo"), Some(value)) => Choice(&["group"]).accepts(value),
        ("queue_add", _, Some(value)) => Choice(&["single", "group"]).accepts(value),
        _ => false,
    };
    valid_intent
        && (!recovery || payload.get("positionEstimated") == Some(&Value::Bool(true)))
        && payload.len() == 1 + identity.len() + specific.len() + usize::from(intent.is_some())
        && fields(payload, &[("queueId", Id)])
        && fields(payload, identity)
        && fields(payload, specific)
}
