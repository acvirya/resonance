use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tauri_app_lib::youtube_resolver::{Provider, race_providers};
#[tokio::test]
async fn starts_both_returns_first_success_and_drops_loser() {
    struct Dropped(Arc<AtomicBool>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let dropped = Arc::new(AtomicBool::new(false));
    let began = Arc::new(tokio::sync::Barrier::new(2));
    let result = race_providers(None, |provider| {
        let dropped = dropped.clone();
        let began = began.clone();
        async move {
            let _guard = Dropped(dropped);
            began.wait().await;
            if provider == Provider::YtDlp {
                std::future::pending::<()>().await;
            }
            Ok::<_, String>("audio")
        }
    })
    .await
    .unwrap();
    assert_eq!(result, (Provider::Newpipe, "audio"));
    assert!(dropped.load(Ordering::SeqCst));
}
#[tokio::test]
async fn early_failure_waits_for_success_and_both_errors_are_reported() {
    let result = race_providers(None, |provider| async move {
        if provider == Provider::YtDlp {
            Err("primary failed".into())
        } else {
            tokio::task::yield_now().await;
            Ok(42)
        }
    })
    .await
    .unwrap();
    assert_eq!(result, (Provider::Newpipe, 42));
    let error = race_providers::<(), _, _>(None, |provider| async move {
        Err(format!("{provider:?} failed"))
    })
    .await
    .unwrap_err();
    assert!(error.contains("YtDlp failed") && error.contains("Newpipe failed"));
    let result = race_providers(Some(Provider::YtDlp), |provider| async move {
        assert_eq!(provider, Provider::Newpipe);
        Ok::<_, String>(1)
    })
    .await
    .unwrap();
    assert_eq!(result.1, 1);
}

#[tokio::test]
async fn terminal_error_cancels_the_other_provider() {
    for error in [
        "PaidContentException",
        "Private video",
        "Video has been removed",
    ] {
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            race_providers::<(), _, _>(None, |provider| async move {
                if provider == Provider::Newpipe {
                    std::future::pending::<()>().await;
                }
                Err(error.into())
            }),
        )
        .await
        .unwrap();
        assert_eq!(result.unwrap_err(), error);
    }
}
