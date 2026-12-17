use crate::event_log::{MembershipScope, RankingHistory};
use sha2::{Digest, Sha256};

const DAY_MS: i64 = 86_400_000;
pub(super) const PLAY_DAYS: u64 = 30;
pub(super) const TRANSITION_RETENTION_MS: i64 = 90 * DAY_MS;

#[derive(Default)]
pub(super) struct Signals {
    pub member: bool,
    pub removed: bool,
    pub favorite: bool,
    pub playlists: i64,
    pub added: i64,
    last_played: i64,
    play_starts: i64,
    latest_evaluable: i64,
    recent_outcomes: i64,
    queue_weight: i64,
    recent_plays: f64,
    transition: f64,
    playlist_transition: f64,
}

fn decay(days: f64, half_life: f64) -> f64 {
    2f64.powf(-days / half_life)
}

impl Signals {
    pub(super) fn apply_history(&mut self, history: &RankingHistory, timestamp: i64) {
        self.last_played = history.last_played;
        self.play_starts = history.play_starts;
        self.latest_evaluable = history.latest_evaluable;
        self.recent_outcomes = history.recent_outcomes;
        self.queue_weight = history.queue_weight;
        self.recent_plays = history
            .daily_plays
            .iter()
            .map(|plays| plays.count as f64 * decay(plays.days_ago as f64, 7.0))
            .sum();
        for transition in &history.transitions {
            let age =
                timestamp.saturating_sub(transition.occurred_at).max(0) as f64 / DAY_MS as f64;
            let direction = transition.direction as f64;
            match transition.scope {
                MembershipScope::Collection => {
                    self.transition += direction * 0.012 * decay(age, 14.0)
                }
                MembershipScope::Favorite => {
                    self.transition += direction * 0.018 * decay(age, 14.0)
                }
                MembershipScope::Playlist => {
                    self.playlist_transition += direction * 0.006 * decay(age, 7.0)
                }
            }
        }
    }

    pub(super) fn is_rediscovery(&self, timestamp: i64, after: i64) -> bool {
        self.play_starts == 0
            || (self.last_played > 0 && timestamp.saturating_sub(self.last_played) >= after)
    }

    pub(super) fn adjustment(&self, timestamp: i64, similarity: f64, best: f64) -> f64 {
        let membership = if self.member {
            0.01
        } else if self.removed {
            -0.02
        } else {
            0.0
        };
        let catalogue = (membership
            + (if self.favorite { 0.02 } else { 0.0 })
            + 0.01 * (1.0 - decay(self.playlists as f64, 1.0))
            + self.transition
            + self.playlist_transition.clamp(-0.012, 0.012))
        .clamp(-0.07, 0.07);
        let last = if self.last_played != 0 {
            self.last_played
        } else if self.member {
            self.added
        } else {
            0
        };
        let age = (timestamp.saturating_sub(last).max(0)) as f64 / DAY_MS as f64;
        let discovery = if last != 0
            && !self.removed
            && self.latest_evaluable >= 0
            && best - similarity <= 0.03
        {
            0.01 * (1.0 - decay((age - 14.0).max(0.0), 14.0))
        } else {
            0.0
        };
        let cooldown = if self.last_played != 0 {
            -0.025 * (1.0 - age).max(0.0)
        } else {
            0.0
        };
        (catalogue
            + discovery
            + cooldown
            + 0.02 * (1.0 - decay(self.recent_plays, 3.0))
            + 0.01 * self.recent_outcomes as f64
            + 0.0005 * self.queue_weight as f64)
            .clamp(-0.10, 0.10)
    }
}

pub(super) fn jitter(batch: &str, id: &str) -> f64 {
    let mut hash = Sha256::new();
    hash.update(batch.as_bytes());
    hash.update([0]);
    hash.update(id.as_bytes());
    let bytes = hash.finalize();
    let sample = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    0.01 * (f64::from(sample) / f64::from(u32::MAX) - 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_pilot_caps_and_stable_variation() {
        let now = DAY_MS * 100;
        let signal = Signals {
            member: true,
            favorite: true,
            playlists: 100,
            transition: 0.03,
            playlist_transition: 0.5,
            recent_outcomes: 3,
            queue_weight: 60,
            added: now - DAY_MS * 30,
            ..Default::default()
        };
        assert_eq!(signal.adjustment(now, 0.8, 0.8), 0.10);
        let played = Signals {
            last_played: now,
            recent_plays: 3.0,
            ..Default::default()
        };
        assert!((played.adjustment(now, 0.8, 0.8) + 0.015).abs() < 1e-12);
        let discovery = Signals {
            member: true,
            added: now - DAY_MS * 28,
            ..Default::default()
        };
        assert!((discovery.adjustment(now, 0.8, 0.82) - 0.015).abs() < 1e-12);
        assert_eq!(discovery.adjustment(now, 0.7, 0.82), 0.01);
        assert_eq!(jitter("same", "track"), jitter("same", "track"));
        assert_ne!(jitter("same", "track"), jitter("other", "track"));
        assert!((-0.005..=0.005).contains(&jitter("same", "track")));
    }
}
