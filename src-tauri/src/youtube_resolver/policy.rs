use super::{Provider, terminal_video_error};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Operation {
    Playback,
    Prebuffer,
    Download,
    Analysis,
    MusicSearch,
    VideoSearch,
    ChannelVideos,
    ChannelSearch,
    VideoText,
    Metadata,
}

#[derive(Clone, Default)]
pub(super) struct Policy {
    path: Option<PathBuf>,
    preferences: Arc<Mutex<HashMap<Operation, Provider>>>,
}

impl Policy {
    pub(super) fn load(path: PathBuf) -> Self {
        let preferences = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            preferences: Arc::new(Mutex::new(preferences)),
        }
    }

    pub(super) fn preferred(&self, operation: Operation) -> Provider {
        self.preferences
            .lock()
            .ok()
            .and_then(|map| map.get(&operation).copied())
            .unwrap_or_else(default_provider)
    }

    pub(super) async fn confirm(&self, operation: Operation, provider: Provider) {
        if self.preferred(operation) == provider {
            return;
        }
        let state = self.clone();
        // The preference is a hint. A full disk must never fail playback or a completed download.
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(mut map) = state.preferences.lock() else {
                return;
            };
            map.insert(operation, provider);
            if let Some(path) = state.path.as_ref() {
                let _ = (|| -> std::io::Result<()> {
                    let mut file = tempfile::NamedTempFile::new_in(
                        path.parent().unwrap_or_else(|| std::path::Path::new(".")),
                    )?;
                    serde_json::to_writer(&mut file, &*map)?;
                    file.persist(path)?;
                    Ok(())
                })();
            }
        })
        .await;
    }

    pub(super) async fn run<T, F, Fut>(&self, operation: Operation, request: F) -> Result<T, String>
    where
        F: FnMut(Provider) -> Fut,
        Fut: Future<Output = Result<T, String>>,
    {
        let (provider, value) = self.select(operation, None, request).await?;
        self.confirm(operation, provider).await;
        Ok(value)
    }

    pub(super) async fn select<T, F, Fut>(
        &self,
        operation: Operation,
        excluded: Option<Provider>,
        request: F,
    ) -> Result<(Provider, T), String>
    where
        F: FnMut(Provider) -> Fut,
        Fut: Future<Output = Result<T, String>>,
    {
        let timeout = match operation {
            Operation::Playback => Duration::from_secs(20),
            _ => Duration::from_secs(90),
        };
        attempt(self.preferred(operation), excluded, timeout, request).await
    }
}

pub(super) fn default_provider() -> Provider {
    if cfg!(target_os = "android") {
        Provider::Newpipe
    } else {
        Provider::YtDlp
    }
}

pub(super) async fn attempt<T, F, Fut>(
    first: Provider,
    excluded: Option<Provider>,
    timeout: Duration,
    mut request: F,
) -> Result<(Provider, T), String>
where
    F: FnMut(Provider) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    let mut errors = Vec::new();
    for provider in [first, first.other()] {
        if excluded == Some(provider) {
            continue;
        }
        let result = tokio::time::timeout(timeout, request(provider))
            .await
            .unwrap_or_else(|_| Err("The extractor timed out".into()));
        match result {
            Ok(value) => return Ok((provider, value)),
            Err(error) if terminal_video_error(&error) => return Err(error),
            Err(error) => errors.push(format!(
                "{provider:?}: {}",
                error.chars().take(1000).collect::<String>()
            )),
        }
    }
    Err(format!(
        "The audio source is unavailable. {}",
        errors.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_confirmed_success_changes_the_order_for_its_operation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let policy = Policy::load(path.clone());
        let first = default_provider();
        let mut calls = Vec::new();
        let (provider, _) = policy
            .select(Operation::Playback, None, |p| {
                calls.push(p);
                std::future::ready(if p == first {
                    Err("HTTP 403".into())
                } else {
                    Ok(())
                })
            })
            .await
            .unwrap();
        assert_eq!(calls, [first, first.other()]);
        assert_eq!(policy.preferred(Operation::Playback), first);
        policy.confirm(Operation::Playback, provider).await;
        let restored = Policy::load(path);
        assert_eq!(restored.preferred(Operation::VideoSearch), first);
        assert_eq!(restored.preferred(Operation::Playback), first.other());
        let (provider, _) = restored
            .select(Operation::Playback, None, |_| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(provider, first.other());
    }

    #[tokio::test]
    async fn cancellation_and_failed_attempts_leave_the_hint_intact() {
        let policy = Policy::default();
        let first = default_provider();
        let task = policy.run(Operation::VideoText, |_| {
            std::future::pending::<Result<(), String>>()
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(5), task)
                .await
                .is_err()
        );
        assert!(
            policy
                .run(Operation::VideoText, |_| async {
                    Err::<(), _>("offline".into())
                })
                .await
                .is_err()
        );
        assert_eq!(policy.preferred(Operation::VideoText), first);
    }
}
