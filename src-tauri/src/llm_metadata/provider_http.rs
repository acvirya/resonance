use super::Failure;
use reqwest::{RequestBuilder, header::HeaderMap};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_ATTEMPTS: u32 = 3;
const MAX_LOCAL_WAIT: Duration = Duration::from_secs(90);

/// Retry OpenRouter in place so transient failures do not repeat video extraction.
/// Longer waits return to the durable job queue instead of sleeping inside the worker.
pub(super) async fn request(
    request: RequestBuilder,
    attempts: u32,
    manual: bool,
    mut observe: impl FnMut(&Value),
) -> Result<Value, Failure> {
    let mut waited = Duration::ZERO;
    for attempt in 1..=attempts {
        let next = request.try_clone().ok_or_else(|| {
            Failure::terminal("The OpenRouter request cannot be sent again".into())
        })?;
        match send(next, 2 * 1024 * 1024, false, |_| {}, &mut observe).await {
            Ok(payload) => return Ok(payload),
            Err(mut failure) => {
                if !failure.retry || (failure.network && !manual) || attempts == 1 {
                    return Err(failure);
                }
                let delay = failure.retry_after.unwrap_or_else(|| {
                    let jitter = u64::from(uuid::Uuid::new_v4().as_bytes()[0]) * 4;
                    Duration::from_secs(2 * 4_u64.pow(attempt - 1)) + Duration::from_millis(jitter)
                });
                if attempt == attempts || waited.saturating_add(delay) > MAX_LOCAL_WAIT {
                    // The queue handles the next attempt and persists the provider cooldown.
                    failure.retry_after = Some(delay);
                    return Err(failure);
                }
                waited += delay;
                tokio::time::sleep(delay).await;
            }
        }
    }
    unreachable!("provider requests always have at least one attempt");
}

pub(super) async fn extraction_request(
    builder: RequestBuilder,
    manual: bool,
    observe: impl FnMut(&Value),
) -> Result<Value, Failure> {
    request(builder, MAX_ATTEMPTS, manual, observe).await
}

pub(super) async fn catalogue_request(builder: RequestBuilder) -> Result<Value, Failure> {
    send(builder, 12 * 1024 * 1024, false, |_| {}, &mut |_| {}).await
}

pub(super) async fn batch_submit(builder: RequestBuilder) -> Result<Value, Failure> {
    let mut status = None;
    let result = send(
        builder,
        2 * 1024 * 1024,
        true,
        |code| status = Some(code),
        &mut |_| {},
    )
    .await;
    match result {
        Err(error) if error.network && status.is_none() && error.before_send => Err(error),
        Err(error) if error.retry && status == Some(429) => Err(Failure::transient(
            error.message, Some(error.retry_after.unwrap_or(Duration::from_secs(60))),
        )),
        Err(error) if error.retry => Err(Failure::terminal(
            "Batch submission could not be verified. Check the batch in OpenRouter before retrying.".into(),
        )),
        other => other,
    }
}

pub(super) async fn batch_poll(builder: RequestBuilder) -> Result<Value, Failure> {
    let mut status = None;
    let outcome = send(
        builder,
        2 * 1024 * 1024,
        true,
        |code| status = Some(code),
        &mut |_| {},
    )
    .await;
    match status {
        Some(404 | 410) => Err(Failure::terminal(
            "Batch results are unavailable for this API key or have expired.".into(),
        )),
        _ => outcome,
    }
}

async fn send(
    request: RequestBuilder,
    max_bytes: usize,
    allow_inline_error: bool,
    on_status: impl FnOnce(u16),
    observe: &mut impl FnMut(&Value),
) -> Result<Value, Failure> {
    let mut response = request.send().await.map_err(|error| transport(&error))?;
    let status = response.status();
    on_status(status.as_u16());
    let headers = response.headers().clone();
    let mut bytes = Vec::new();
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) if status.is_success() => return Err(transport(&error)),
            Err(_) => break,
        };
        if bytes.len() + chunk.len() > max_bytes {
            if status.is_success() {
                return Err(Failure::terminal(
                    "The OpenRouter response is too large".into(),
                ));
            }
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    let payload: Option<Value> = serde_json::from_slice(&bytes).ok();
    if let Some(data) = &payload {
        observe(data);
    }
    let error = payload.as_ref().and_then(|data| {
        data.get("error")
            .filter(|value| !value.is_null())
            .or_else(|| {
                data.pointer("/choices/0/error")
                    .filter(|value| !value.is_null())
            })
    });
    if !status.is_success() || (!allow_inline_error && error.is_some()) {
        let status = if status.is_success() {
            error
                .and_then(|e| e["code"].as_u64())
                .and_then(|code| u16::try_from(code).ok())
                .filter(|code| (400..=599).contains(code))
                .unwrap_or(502)
        } else {
            status.as_u16()
        };
        return Err(http_failure(
            status,
            error.unwrap_or(&Value::Null),
            &headers,
            SystemTime::now(),
        ));
    }
    let payload = payload.ok_or_else(|| {
        Failure::transient(
            "The OpenRouter response was interrupted or invalid".into(),
            None,
        )
    })?;
    match payload
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
    {
        Some("error") => {
            return Err(Failure::transient(
                "OpenRouter could not complete the response".into(),
                None,
            ));
        }
        Some("content_filter") => {
            return Err(Failure::terminal(
                "OpenRouter rejected the content for this track".into(),
            ));
        }
        _ => {}
    }
    Ok(payload)
}

fn transport(error: &reqwest::Error) -> Failure {
    if error.is_builder() {
        return Failure::terminal("Check the OpenRouter request settings".into());
    }
    let message = if error.is_timeout() {
        "The OpenRouter request timed out".into()
    } else {
        "Could not connect to OpenRouter".into()
    };
    Failure {
        before_send: error.is_connect(),
        ..Failure::network(message)
    }
}

fn http_failure(status: u16, error: &Value, headers: &HeaderMap, now: SystemTime) -> Failure {
    let name = "OpenRouter";
    let retry_after = retry_after(headers, now);
    let metadata = &error["metadata"];
    match metadata["limit_source"].as_str() {
        Some("openrouter_free_tier_daily") => {
            let day = 24 * 60 * 60;
            let elapsed = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() % day;
            let until_reset = Duration::from_secs(day - elapsed);
            return Failure::transient(
                "Jatah harian model gratis OpenRouter habis".into(),
                Some(until_reset.max(retry_after.unwrap_or_default())),
            );
        }
        Some("openrouter_free_tier_per_minute") => {
            return Failure::transient(
                "The free OpenRouter model reached its per-minute rate limit".into(),
                Some(
                    retry_after
                        .or_else(|| reset_after(headers, metadata, now))
                        .unwrap_or(Duration::from_secs(60)),
                ),
            );
        }
        Some("upstream_provider_shared_pool") => {
            return Failure::transient(
                "The selected OpenRouter provider is rate limiting requests".into(),
                retry_after,
            );
        }
        Some("openrouter_in_flight_budget") if retry_after.is_some() => {
            return Failure::transient(
                "OpenRouter is waiting for active requests to finish".into(),
                retry_after,
            );
        }
        Some(
            "openrouter_key_limit"
            | "openrouter_credits"
            | "openrouter_guardrail_budget"
            | "openrouter_workspace_budget",
        ) => {
            return Failure::paused("The OpenRouter credit or budget limit was reached".into());
        }
        _ => {}
    }
    match metadata["error_type"].as_str() {
        Some("authentication" | "permission_denied") => {
            return Failure::paused("Check the OpenRouter API key and permissions".into());
        }
        Some("payment_required" | "token_limit_exceeded") => {
            return Failure::paused("The OpenRouter credit limit was reached".into());
        }
        Some("content_policy_violation" | "refusal") => {
            return Failure::terminal("OpenRouter rejected the content for this track".into());
        }
        Some(
            "invalid_request"
            | "invalid_prompt"
            | "context_length_exceeded"
            | "max_tokens_exceeded"
            | "string_too_long"
            | "payload_too_large"
            | "unprocessable"
            | "precondition_failed",
        ) => {
            return Failure::terminal("OpenRouter rejected the request size or format".into());
        }
        Some("rate_limit_exceeded") => {
            return Failure::transient(
                "The OpenRouter rate limit was reached".into(),
                retry_after.or_else(|| reset_after(headers, metadata, now)),
            );
        }
        Some("provider_overloaded" | "provider_unavailable" | "server" | "timeout") => {
            return Failure::transient(
                format!("Provider OpenRouter mengalami gangguan (HTTP {status})"),
                retry_after,
            );
        }
        _ => {}
    }
    if status == 403
        && ["reasons", "patterns", "flagged_input"]
            .iter()
            .any(|key| metadata.get(key).is_some())
    {
        return Failure::terminal("OpenRouter blocked the request for this track".into());
    }
    match status {
        401 | 403 => Failure::paused(format!("Check the {name} API key and permissions")),
        402 => Failure::paused(format!("The {name} credit limit was reached")),
        429 => Failure::transient(
            format!("The {name} rate limit was reached"),
            retry_after.or_else(|| reset_after(headers, metadata, now)),
        ),
        408 | 500..=599 => Failure::transient(
            format!("{name} mengalami gangguan (HTTP {status})"),
            retry_after,
        ),
        404 => Failure::paused(
            "The OpenRouter model or endpoint is unavailable. Check the model settings.".into(),
        ),
        _ => Failure::terminal(format!("{name} rejected the request (HTTP {status})")),
    }
}

pub(super) fn retry_after(headers: &HeaderMap, now: SystemTime) -> Option<Duration> {
    let value = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    value
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
        .or_else(|| {
            let date = httpdate::parse_http_date(value).ok()?;
            Some(date.duration_since(now).unwrap_or_default())
        })
}

fn reset_after(headers: &HeaderMap, metadata: &Value, now: SystemTime) -> Option<Duration> {
    let header = "x-ratelimit-reset";
    let epoch_millis = headers
        .get(header)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .or_else(|| {
            let (_, value) = metadata["headers"]
                .as_object()?
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(header))?;
            value.as_u64().or_else(|| value.as_str()?.parse().ok())
        })?;
    UNIX_EPOCH
        .checked_add(Duration::from_millis(epoch_millis))
        .map(|when| when.duration_since(now).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::get};
    use serde_json::json;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn openrouter_honors_rate_limit_windows_and_distinguishes_in_flight_budget() {
        let now = UNIX_EPOCH + Duration::from_secs(86_300);
        let mut headers = HeaderMap::new();
        let minute = json!({"metadata":{
            "limit_source":"openrouter_free_tier_per_minute",
            "headers":{"X-RateLimit-Reset":"86341000"}
        }});
        let classify =
            |status, error: &Value, headers: &HeaderMap| http_failure(status, error, headers, now);
        assert_eq!(
            classify(429, &minute, &headers).retry_after,
            Some(Duration::from_secs(41))
        );
        headers.insert("x-ratelimit-reset", "86333000".parse().unwrap());
        assert_eq!(
            classify(429, &minute, &headers).retry_after,
            Some(Duration::from_secs(33))
        );
        let date = httpdate::fmt_http_date(now + Duration::from_secs(45));
        headers.insert("retry-after", date.parse().unwrap());
        assert_eq!(
            classify(429, &minute, &headers).retry_after,
            Some(Duration::from_secs(45))
        );
        let daily = json!({"metadata":{"limit_source":"openrouter_free_tier_daily"}});
        assert_eq!(
            classify(429, &daily, &headers).retry_after,
            Some(Duration::from_secs(100))
        );
        let inflight = json!({"metadata":{"limit_source":"openrouter_in_flight_budget"}});
        assert!(classify(402, &inflight, &headers).retry);
        assert!(classify(402, &inflight, &HeaderMap::new()).pause);
        assert!(classify(402, &Value::Null, &headers).pause);
        for status in [408, 429, 502, 503, 524, 529] {
            assert!(classify(status, &Value::Null, &headers).retry);
        }
        let moderation = json!({"metadata":{"error_type":"content_policy_violation"}});
        let failure = classify(403, &moderation, &headers);
        assert!(!failure.retry && !failure.pause);
    }

    #[tokio::test]
    async fn retries_a_timed_out_request_and_defers_long_server_waits() {
        let calls = Arc::new(AtomicUsize::new(0));
        let recorded = calls.clone();
        let router = Router::new()
            .route(
                "/timeout",
                get(move || async move {
                    if recorded.fetch_add(1, Ordering::Relaxed) == 0 {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                    Json(json!({"ok":true}))
                }),
            )
            .route(
                "/defer",
                get(|| async {
                    (StatusCode::SERVICE_UNAVAILABLE, [("retry-after", "120")]).into_response()
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async { axum::serve(listener, router).await.unwrap() });
        let client = reqwest::Client::new();
        let result = extraction_request(
            client
                .get(format!("{url}/timeout"))
                .timeout(Duration::from_millis(500)),
            true,
            |_| {},
        )
        .await
        .unwrap_or_else(|err| panic!("{}", err.message));
        assert_eq!(result["ok"], true);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let failure = tokio::time::timeout(
            Duration::from_secs(3),
            extraction_request(client.get(format!("{url}/defer")), true, |_| {}),
        )
        .await
        .expect("long waits should return to the queue")
        .expect_err("503");
        assert!(failure.retry);
        assert_eq!(failure.retry_after, Some(Duration::from_secs(120)));
        server.abort();
    }
}
