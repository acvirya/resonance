use tauri_app_lib::youtube_resolver::{Provider, fallback};

#[tokio::test]
async fn only_the_first_successful_provider_is_called() {
    let mut calls = Vec::new();
    let result = fallback(None, |provider| {
        calls.push(provider);
        std::future::ready(Ok(42))
    })
    .await
    .unwrap();
    assert_eq!(calls, [result.0]);
}

#[tokio::test]
async fn restrictions_stop_fallback_but_provider_errors_do_not() {
    for message in [
        "PaidContentException",
        "Private video",
        "HTTP 403",
        "Sign in to confirm that you're not a bot",
    ] {
        let mut calls = Vec::new();
        let result = fallback(None, |provider| {
            calls.push(provider);
            std::future::ready(if calls.len() == 1 {
                Err(message.into())
            } else {
                Ok(())
            })
        })
        .await;
        if message.contains("403") || message.contains("bot") {
            assert_eq!(calls.len(), 2);
            assert!(result.is_ok());
        } else {
            assert_eq!(calls.len(), 1);
            assert_eq!(result.unwrap_err(), message);
        }
    }
}

#[tokio::test]
async fn failed_stream_is_excluded_and_both_errors_are_reported() {
    let result = fallback(Some(Provider::YtDlp), |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(result.0, Provider::Newpipe);
    let error = fallback::<(), _, _>(None, |p| async move { Err(format!("{p:?} failed")) })
        .await
        .unwrap_err();
    assert!(error.contains("YtDlp failed") && error.contains("Newpipe failed"));
}
