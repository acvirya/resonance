use super::Failure;
use reqwest::{RequestBuilder, header::HeaderMap};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Service {
    Tavily,
    OpenRouter,
}

impl Service {
    fn name(self) -> &'static str {
        match self {
            Self::Tavily => "Tavily",
            Self::OpenRouter => "OpenRouter",
        }
    }
}

const MAX_ATTEMPTS: u32 = 3;
const MAX_LOCAL_WAIT: Duration = Duration::from_secs(90);

/// Retry the failed request in place so an OpenRouter retry does not repeat Tavily searches.
/// Longer waits return to the durable job queue instead of sleeping inside the worker.
pub(super) async fn request(
    service: Service,
    request: RequestBuilder,
    attempts: u32,
    mut observe: impl FnMut(&Value),
) -> Result<Value, Failure> {
    let mut waited = Duration::ZERO;
    for attempt in 1..=attempts {
        let next = request.try_clone().ok_or_else(|| {
            Failure::terminal(format!(
                "Permintaan {} tidak dapat dikirim ulang",
                service.name()
            ))
        })?;
        match send(service, next, &mut observe).await {
            Ok(payload) => return Ok(payload),
            Err(mut failure) => {
                if !failure.retry || attempts == 1 {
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
    service: Service,
    builder: RequestBuilder,
    observe: impl FnMut(&Value),
) -> Result<Value, Failure> {
    request(service, builder, MAX_ATTEMPTS, observe).await
}

async fn send(
    service: Service,
    request: RequestBuilder,
    observe: &mut impl FnMut(&Value),
) -> Result<Value, Failure> {
    let mut response = request
        .send()
        .await
        .map_err(|error| transport(service, &error))?;
    let status = response.status();
    let headers = response.headers().clone();
    let mut bytes = Vec::new();
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) if status.is_success() => return Err(transport(service, &error)),
            Err(_) => break,
        };
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            if status.is_success() {
                return Err(Failure::terminal(format!(
                    "Respons {} terlalu besar",
                    service.name()
                )));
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
                (service == Service::OpenRouter)
                    .then(|| {
                        data.pointer("/choices/0/error")
                            .filter(|value| !value.is_null())
                    })
                    .flatten()
            })
    });
    if !status.is_success() || error.is_some() {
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
            service,
            status,
            error.unwrap_or(&Value::Null),
            &headers,
            SystemTime::now(),
        ));
    }
    let payload = payload.ok_or_else(|| {
        Failure::transient(
            format!("Respons {} terputus atau tidak valid", service.name()),
            None,
        )
    })?;
    if service == Service::OpenRouter {
        match payload
            .pointer("/choices/0/finish_reason")
            .and_then(Value::as_str)
        {
            Some("error") => {
                return Err(Failure::transient(
                    "OpenRouter gagal menyelesaikan respons".into(),
                    None,
                ));
            }
            Some("content_filter") => {
                return Err(Failure::terminal(
                    "OpenRouter menolak konten untuk lagu ini".into(),
                ));
            }
            _ => {}
        }
    }
    Ok(payload)
}

fn transport(service: Service, error: &reqwest::Error) -> Failure {
    if error.is_builder() {
        return Failure::terminal(format!("Periksa konfigurasi permintaan {}", service.name()));
    }
    let message = if error.is_timeout() {
        format!("Permintaan ke {} kehabisan waktu", service.name())
    } else {
        format!("Koneksi ke {} bermasalah", service.name())
    };
    Failure::transient(message, None)
}

fn http_failure(
    service: Service,
    status: u16,
    error: &Value,
    headers: &HeaderMap,
    now: SystemTime,
) -> Failure {
    let name = service.name();
    let retry_after = retry_after(headers, now);
    let metadata = &error["metadata"];
    if service == Service::OpenRouter {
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
                    "Batas per menit model gratis OpenRouter tercapai".into(),
                    Some(
                        retry_after
                            .or_else(|| reset_after(headers, metadata, now))
                            .unwrap_or(Duration::from_secs(60)),
                    ),
                );
            }
            Some("upstream_provider_shared_pool") => {
                return Failure::transient(
                    "Provider OpenRouter sedang membatasi permintaan".into(),
                    retry_after,
                );
            }
            Some("openrouter_in_flight_budget") if retry_after.is_some() => {
                return Failure::transient(
                    "OpenRouter menunggu permintaan aktif selesai".into(),
                    retry_after,
                );
            }
            Some(
                "openrouter_key_limit"
                | "openrouter_credits"
                | "openrouter_guardrail_budget"
                | "openrouter_workspace_budget",
            ) => {
                return Failure::paused("Batas kredit atau anggaran OpenRouter tercapai".into());
            }
            _ => {}
        }
        match metadata["error_type"].as_str() {
            Some("authentication" | "permission_denied") => {
                return Failure::paused("Periksa API key dan izin OpenRouter".into());
            }
            Some("payment_required" | "token_limit_exceeded") => {
                return Failure::paused("Batas kredit OpenRouter tercapai".into());
            }
            Some("content_policy_violation" | "refusal") => {
                return Failure::terminal("OpenRouter menolak konten untuk lagu ini".into());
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
                return Failure::terminal(
                    "OpenRouter menolak ukuran atau format permintaan".into(),
                );
            }
            Some("rate_limit_exceeded") => {
                return Failure::transient(
                    "Batas permintaan OpenRouter tercapai".into(),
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
            return Failure::terminal("OpenRouter memblokir permintaan untuk lagu ini".into());
        }
    }
    match status {
        401 | 403 => Failure::paused(format!("Periksa API key dan izin {name}")),
        402 => Failure::paused(format!("Batas kredit {name} tercapai")),
        432 | 433 if service == Service::Tavily => {
            Failure::paused(format!("Batas kredit Tavily tercapai (HTTP {status})"))
        }
        429 => Failure::transient(
            format!("Batas permintaan {name} tercapai"),
            retry_after.or_else(|| {
                (service == Service::OpenRouter)
                    .then(|| reset_after(headers, metadata, now))
                    .flatten()
            }),
        ),
        434 if service == Service::Tavily => {
            Failure::transient("Kapasitas Tavily sementara penuh".into(), retry_after)
        }
        408 | 500..=599 => Failure::transient(
            format!("{name} mengalami gangguan (HTTP {status})"),
            retry_after,
        ),
        404 if service == Service::OpenRouter => Failure::paused(
            "Model atau endpoint OpenRouter tidak tersedia. Periksa pengaturan model.".into(),
        ),
        _ => Failure::terminal(format!("{name} menolak permintaan (HTTP {status})")),
    }
}

fn retry_after(headers: &HeaderMap, now: SystemTime) -> Option<Duration> {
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
    fn tavily_separates_backoff_from_credential_credit_and_validation_errors() {
        let mut headers = HeaderMap::new();
        let now = UNIX_EPOCH + Duration::from_secs(100);
        headers.insert("retry-after", "60".parse().unwrap());
        let classify = |status| http_failure(Service::Tavily, status, &Value::Null, &headers, now);
        assert_eq!(classify(429).retry_after, Some(Duration::from_secs(60)));
        for status in [408, 429, 434, 500, 503, 524] {
            assert!(classify(status).retry);
            assert!(!classify(status).pause);
        }
        for status in [401, 403, 432, 433] {
            assert!(classify(status).pause);
            assert!(!classify(status).retry);
        }
        for status in [400, 422] {
            assert!(!classify(status).retry);
            assert!(!classify(status).pause);
        }
    }

    #[test]
    fn openrouter_honors_rate_limit_windows_and_distinguishes_in_flight_budget() {
        let now = UNIX_EPOCH + Duration::from_secs(86_300);
        let mut headers = HeaderMap::new();
        let minute = json!({"metadata":{
            "limit_source":"openrouter_free_tier_per_minute",
            "headers":{"X-RateLimit-Reset":"86341000"}
        }});
        let classify = |status, error: &Value, headers: &HeaderMap| {
            http_failure(Service::OpenRouter, status, error, headers, now)
        };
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
            Service::OpenRouter,
            client
                .get(format!("{url}/timeout"))
                .timeout(Duration::from_millis(500)),
            |_| {},
        )
        .await
        .unwrap_or_else(|err| panic!("{}", err.message));
        assert_eq!(result["ok"], true);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let failure = tokio::time::timeout(
            Duration::from_secs(3),
            extraction_request(
                Service::OpenRouter,
                client.get(format!("{url}/defer")),
                |_| {},
            ),
        )
        .await
        .expect("long waits should return to the queue")
        .err()
        .expect("503");
        assert!(failure.retry);
        assert_eq!(failure.retry_after, Some(Duration::from_secs(120)));
        server.abort();
    }
}
