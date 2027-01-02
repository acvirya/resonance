use std::{sync::LazyLock, time::Duration};
use tokio::sync::watch;

static ONLINE: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(true).0);

#[tauri::command]
pub fn set_network_online(online: bool) {
    ONLINE.send_if_modified(|current| {
        let changed = *current != online;
        *current = online;
        changed
    });
}

pub fn online() -> bool {
    *ONLINE.borrow()
}

pub fn subscribe() -> watch::Receiver<bool> {
    ONLINE.subscribe()
}

// Extractors return text instead of typed transport errors. Keep HTTP responses
// and content restrictions on their existing retry policies.
pub fn is_transport(error: &str) -> bool {
    let error = error.to_lowercase();
    let http_status = error
        .split(|c: char| !c.is_ascii_digit())
        .any(|part| matches!(part, "403" | "408" | "429" | "500" | "502" | "503" | "504"));
    !http_status
        && ![
            "http error",
            "http status",
            "too many requests",
            "private",
            "paidcontent",
            "sign in to confirm",
        ]
        .iter()
        .any(|s| error.contains(s))
        && [
            "network",
            "connection",
            "dns",
            "resolve host",
            "unknownhost",
            "unreachable",
            "timed out",
            "timeout",
            "error sending request",
            "error decoding response body",
            "not responding",
            "did not respond",
            "broken pipe",
            "socket",
            "offline",
            "failed to connect",
            "name resolution",
            "no route to host",
            "unexpected eof",
            "koneksi",
            "batas waktu",
            "tidak merespons",
            "connection refused",
            "could not connect",
        ]
        .iter()
        .any(|s| error.contains(s))
}

pub async fn wait() {
    let mut state = subscribe();
    if *state.borrow_and_update() {
        // A connected interface can still have no route to the provider.
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(30)) => {},
            _ = state.changed() => {},
        }
    }
    let _ = state.wait_for(|online| *online).await;
}

#[test]
fn transport_errors_are_distinct_from_provider_responses() {
    assert!(is_transport("NewPipe: UnknownHostException"));
    assert!(is_transport("Connection reset by peer"));
    assert!(!is_transport("HTTP Error 429: retry connection"));
    assert!(!is_transport("Private video"));
    assert!(!is_transport("503 network error"));
    assert!(is_transport("network error at port 40322"));
}
