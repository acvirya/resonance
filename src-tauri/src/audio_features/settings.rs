use super::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub(crate) enum Schedule {
    #[default]
    Hourly,
    Interval {
        minutes: u32,
    },
    Daily {
        hour: u32,
        minute: u32,
    },
    Ready {
        count: u32,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Settings {
    pub offline_enabled: bool,
    pub extraction_enabled: bool,
    // The old useGpu value was saved even if the user never changed the CPU default.
    pub prefer_gpu: bool,
    pub arousal_below: f64,
    pub arousal_above: f64,
    pub minimum_similarity: f64,
    pub schedule: Schedule,
    pub concurrent_chunks: usize,
    pub cpu_threads: usize,
    pub minimum_battery: u8,
    pub maximum_temperature: u8,
    pub thermal_cooldown_seconds: u32,
    pub max_inference_seconds: u32,
    pub inference_cooldown_seconds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            offline_enabled: false,
            extraction_enabled: false,
            prefer_gpu: true,
            arousal_below: 1.0,
            arousal_above: 1.0,
            minimum_similarity: 0.80,
            schedule: Schedule::Hourly,
            concurrent_chunks: 1,
            cpu_threads: 4,
            minimum_battery: 50,
            maximum_temperature: 80,
            thermal_cooldown_seconds: 60,
            max_inference_seconds: 300,
            inference_cooldown_seconds: 60,
        }
    }
}

const KEY: &str = "recommendation.settings.v1";
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) const NEXT_RUN: &str = "recommendation.nextRun.v1";

impl Settings {
    pub(crate) fn read(db: &Connection) -> Result<Self> {
        get(db, KEY)?.map_or_else(
            || Ok(Self::default()),
            |value| serde_json::from_str(&value).map_err(|error| error.to_string()),
        )
    }

    pub(crate) fn write(&self, db: &Connection) -> Result<()> {
        self.validate()?;
        put(
            db,
            KEY,
            &serde_json::to_string(self).map_err(|error| error.to_string())?,
        )
    }

    fn validate(&self) -> Result<()> {
        let valid_schedule = match self.schedule {
            Schedule::Hourly => true,
            Schedule::Interval { minutes } => (1..=10_080).contains(&minutes),
            Schedule::Daily { hour, minute } => hour < 24 && minute < 60,
            Schedule::Ready { count } => (1..=100_000).contains(&count),
        };
        if !valid_schedule
            || ![self.arousal_below, self.arousal_above]
                .iter()
                .all(|n| (0.0..=8.0).contains(n))
            || !(0.0..=1.0).contains(&self.minimum_similarity)
            || !(1..=4).contains(&self.concurrent_chunks)
            || !(1..=16).contains(&self.cpu_threads)
            || self.minimum_battery > 100
            || !(40..=95).contains(&self.maximum_temperature)
            || !(5..=1800).contains(&self.thermal_cooldown_seconds)
            || !(10..=1800).contains(&self.max_inference_seconds)
            || !(5..=1800).contains(&self.inference_cooldown_seconds)
        {
            return Err("Recommendation settings are outside the supported range".into());
        }
        Ok(())
    }
}

pub(super) fn get(db: &Connection, key: &str) -> Result<Option<String>> {
    db.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
        r.get(0)
    })
    .optional()
    .map_err(|error| error.to_string())
}

pub(super) fn put(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2)
                ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [key, value],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
impl Schedule {
    pub(super) fn next(&self, now: i64) -> i64 {
        use chrono::{Days, Local, TimeZone};
        match *self {
            Self::Hourly => now + 3_600_000,
            Self::Interval { minutes } => now + i64::from(minutes) * 60_000,
            Self::Ready { .. } => now,
            Self::Daily { hour, minute } => {
                let date = Local
                    .timestamp_millis_opt(now)
                    .single()
                    .unwrap_or_else(Local::now)
                    .date_naive();
                (0..=2)
                    .filter_map(|days| date.checked_add_days(Days::new(days)))
                    .filter_map(|day| day.and_hms_opt(hour, minute, 0))
                    .flat_map(|time| {
                        // When DST skips the selected wall time, use the next available minute.
                        (0..=120)
                            .filter_map(move |minutes| {
                                let wall = time + chrono::Duration::minutes(minutes);
                                Local
                                    .from_local_datetime(&wall)
                                    .earliest()
                                    .map(|t| t.timestamp_millis())
                            })
                            .take(1)
                    })
                    .find(|&time| time > now)
                    .unwrap_or(now + 86_400_000)
            }
        }
    }

    pub(super) fn due(&self, now: i64, next: i64, ready: u64, force: bool) -> bool {
        ready > 0
            && (force
                || match self {
                    Self::Ready { count } => ready >= u64::from(*count),
                    _ => now >= next,
                })
    }
}

#[cfg(all(test, any(target_os = "windows", target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn gpu_is_preferred_by_default_and_explicit_cpu_preference_persists() {
        let db = Connection::open_in_memory().unwrap();
        db.execute(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT)",
            [],
        )
        .unwrap();
        assert!(Settings::read(&db).unwrap().prefer_gpu);
        put(&db, KEY, r#"{"extractionEnabled":true}"#).unwrap();
        assert!(Settings::read(&db).unwrap().prefer_gpu);
        put(&db, KEY, r#"{"extractionEnabled":true,"useGpu":false}"#).unwrap();
        let mut settings = Settings::read(&db).unwrap();
        assert!(settings.extraction_enabled);
        assert!(settings.prefer_gpu);

        settings.prefer_gpu = false;
        settings.write(&db).unwrap();
        assert_eq!(Settings::read(&db).unwrap(), settings);
    }

    #[test]
    fn ignores_legacy_ranking_selection_without_resetting_settings() {
        let db = Connection::open_in_memory().unwrap();
        db.execute(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT)",
            [],
        )
        .unwrap();
        put(
            &db,
            KEY,
            r#"{"offlineEnabled":true,"rankingVersion":"v1","arousalBelow":2}"#,
        )
        .unwrap();
        let settings = Settings::read(&db).unwrap();
        assert!(settings.offline_enabled);
        assert_eq!(settings.arousal_below, 2.);
        assert_eq!(
            settings.minimum_similarity,
            Settings::default().minimum_similarity
        );
        settings.write(&db).unwrap();
        assert!(!get(&db, KEY).unwrap().unwrap().contains("rankingVersion"));
    }

    #[test]
    fn validates_normalized_minimum_similarity() {
        for minimum_similarity in [0.0, 0.85, 1.0] {
            assert!(
                Settings {
                    minimum_similarity,
                    ..Settings::default()
                }
                .validate()
                .is_ok()
            );
        }
        for minimum_similarity in [-0.1, 1.1, f64::NAN] {
            assert!(
                Settings {
                    minimum_similarity,
                    ..Settings::default()
                }
                .validate()
                .is_err()
            );
        }
    }

    #[test]
    fn persisted_deadline_and_manual_ready_threshold() {
        assert_eq!(Schedule::Hourly.next(12), 3_600_012);
        let schedule = Schedule::Ready { count: 2 };
        assert!(!schedule.due(50, 10, 1, false));
        assert!(schedule.due(50, 10, 1, true));
        assert!(!schedule.due(50, 10, 0, true));
        assert!(Schedule::Interval { minutes: 5 }.due(50, 10, 1, false));
        let daily = Schedule::Daily {
            hour: 0,
            minute: 15,
        };
        assert!(daily.next(1_760_000_000_000) > 1_760_000_000_000);
    }
}
