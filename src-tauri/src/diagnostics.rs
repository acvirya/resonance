//! Bounded provider diagnostics and delivery of actionable background errors.
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Runtime};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at: i64,
    pub provider: &'static str,
    pub operation: &'static str,
    pub duration_ms: u64,
    pub outcome: &'static str,
}
#[derive(Default)]
pub struct Journal(VecDeque<Event>);
impl Journal {
    pub fn push(&mut self, event: Event) {
        if self.0.len() == 256 {
            self.0.pop_front();
        }
        self.0.push_back(event);
    }
    pub fn snapshot(&self) -> Vec<Event> {
        self.0.iter().cloned().collect()
    }
}
fn journal() -> &'static Mutex<Journal> {
    static JOURNAL: OnceLock<Mutex<Journal>> = OnceLock::new();
    JOURNAL.get_or_init(Mutex::default)
}
pub fn category(error: &str) -> &'static str {
    let e = error.to_lowercase();
    if e.contains("missing required visitor data") {
        "visitor_data"
    } else if e.contains("sign in to confirm") && e.contains("not a bot") {
        "bot_challenge"
    } else if e.contains("private") {
        "private"
    } else if [
        "removed",
        "deleted",
        "no longer available",
        "contentnotavailable",
    ]
    .iter()
    .any(|s| e.contains(s))
    {
        "deleted"
    } else if [
        "country",
        "geo",
        "age-restrict",
        "confirm your age",
        "copyright",
        "members-only",
    ]
    .iter()
    .any(|s| e.contains(s))
    {
        "restricted"
    } else if [
        "timeout",
        "timed out",
        "batas waktu",
        "connection",
        "did not respond",
        "not responding",
        "network",
        "dns",
        "error sending request",
        "koneksi",
        "429",
        "503",
    ]
    .iter()
    .any(|s| e.contains(s))
    {
        "network"
    } else if [
        "classnotfound",
        "could not find or load",
        "could not start the bundled tool",
        "not bundled",
        "tidak dapat menjalankan",
        "tidak dibundel",
    ]
    .iter()
    .any(|s| e.contains(s))
    {
        "tools"
    } else if ["disk", "space", "ruang", "database or disk is full"]
        .iter()
        .any(|s| e.contains(s))
    {
        "storage"
    } else {
        "unknown"
    }
}
pub struct Operation {
    provider: &'static str,
    operation: &'static str,
    start: Instant,
    outcome: &'static str,
}
impl Operation {
    pub fn new(provider: &'static str, operation: &'static str) -> Self {
        Self {
            provider,
            operation,
            start: Instant::now(),
            outcome: "cancelled",
        }
    }
    pub fn complete<T>(&mut self, result: &Result<T, String>) {
        self.outcome = match result {
            Ok(_) => "success",
            Err(e) => category(e),
        };
    }
}
impl Drop for Operation {
    fn drop(&mut self) {
        if let Ok(mut journal) = journal().lock() {
            journal.push(Event {
                at: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64,
                provider: self.provider,
                operation: self.operation,
                duration_ms: self.start.elapsed().as_millis().min(u64::MAX as u128) as u64,
                outcome: self.outcome,
            });
        }
    }
}
pub async fn measured<T>(
    provider: &'static str,
    operation: &'static str,
    future: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let mut event = Operation::new(provider, operation);
    let result = future.await;
    event.complete(&result);
    result
}
pub fn events() -> Vec<Event> {
    journal().lock().map(|j| j.snapshot()).unwrap_or_default()
}

pub fn report<R: Runtime>(app: &AppHandle<R>, area: &str, message: &str, context: Option<&str>) {
    #[derive(Clone, Serialize)]
    struct Error<'a> {
        area: &'a str,
        message: &'a str,
        context: Option<&'a str>,
    }
    let _ = app.emit(
        "diagnostic-error",
        Error {
            area,
            message,
            context,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn records_cancelled_race_losers_and_completed_failures_separately() {
        let result: Result<(), String> = measured("newpipe", "unit-failure", async {
            Err("ClassNotFoundException secret".into())
        })
        .await;
        assert!(result.is_err());
        {
            let pending = measured(
                "yt-dlp",
                "unit-cancelled",
                std::future::pending::<Result<(), String>>(),
            );
            tokio::pin!(pending);
            tokio::select! { _ = &mut pending => panic!("pending"), _ = tokio::time::sleep(std::time::Duration::from_millis(1)) => {} }
        }
        let events = events();
        assert!(
            events
                .iter()
                .any(|e| e.operation == "unit-failure" && e.outcome == "tools")
        );
        assert!(
            events
                .iter()
                .any(|e| e.operation == "unit-cancelled" && e.outcome == "cancelled")
        );
    }
    #[test]
    fn bounded_journal_and_safe_categories() {
        let mut journal = Journal::default();
        for at in 0..1000 {
            journal.push(Event {
                at,
                provider: "yt-dlp",
                operation: "resolve",
                duration_ms: 10,
                outcome: category("private video SECRET_URL"),
            });
        }
        let entries = journal.snapshot();
        assert_eq!(entries.len(), 256);
        assert_eq!(entries[0].at, 744);
        let json = serde_json::to_string(&entries).unwrap();
        assert!(!json.contains("SECRET_URL"));
        for (e, want) in [
            ("The process timed out", "network"),
            ("Missing required Visitor Data", "visitor_data"),
            ("Sign in to confirm you’re not a bot", "bot_challenge"),
            ("Sign in to confirm you�re not a bot", "bot_challenge"),
            ("The download connection is not responding", "network"),
            ("Could not start the bundled tool yt-dlp", "tools"),
            ("NewPipe is not bundled with this adapter", "tools"),
            ("ClassNotFoundException", "tools"),
            ("Video has been removed", "deleted"),
            ("not available in your country", "restricted"),
        ] {
            assert_eq!(category(e), want);
        }
    }
}
