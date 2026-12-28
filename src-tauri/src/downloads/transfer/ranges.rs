use super::AudioRequests;
use crate::youtube_resolver::ContentRange;
use reqwest::{
    Response, StatusCode, Url,
    header::{
        CONTENT_ENCODING, CONTENT_RANGE, CONTENT_TYPE, DATE, ETAG, HeaderMap, HeaderName,
        HeaderValue, IF_RANGE, LAST_MODIFIED, RANGE,
    },
};
use std::time::Duration;

pub(super) const RANGE_BYTES: u64 = 256 * 1024;
const MAX_RANGE: u64 = 4 * 1024 * 1024;

// Estimate the next 1.5 seconds from a fully validated response, excluding time spent paused.
fn next_size(bytes: u64, elapsed: Duration) -> u64 {
    let millis = elapsed.as_millis().max(1) as u64;
    (bytes.saturating_mul(1500) / millis).clamp(64 * 1024, MAX_RANGE)
}

#[test]
fn range_size_tracks_the_connection_with_bounded_requests() {
    assert_eq!(
        next_size(RANGE_BYTES, Duration::from_secs(3)),
        RANGE_BYTES / 2
    );
    assert_eq!(next_size(RANGE_BYTES, Duration::from_secs(60)), 64 * 1024);
    assert_eq!(next_size(RANGE_BYTES, Duration::ZERO), MAX_RANGE);
}

pub(super) struct RangeDownload {
    url: Url,
    total: u64,
    size: u64,
    content_type: Option<HeaderValue>,
    validator: (HeaderName, HeaderValue),
}

impl RangeDownload {
    pub(super) fn from_first_response(response: &Response) -> Option<Self> {
        let total = content_range(response)?.total;
        if response.status() != StatusCode::PARTIAL_CONTENT || total <= RANGE_BYTES {
            return None;
        }
        let download = Self {
            url: response.url().clone(),
            total,
            size: RANGE_BYTES,
            content_type: response.headers().get(CONTENT_TYPE).cloned(),
            validator: strong_validator(response.headers())?,
        };
        download.matches(response, 0).then_some(download)
    }

    pub(super) fn total(&self) -> u64 {
        self.total
    }

    pub(super) fn adjust(&mut self, bytes: u64, elapsed: Duration) {
        self.size = next_size(bytes, elapsed);
    }

    pub(super) fn end(&self, start: u64) -> u64 {
        start.saturating_add(self.size).min(self.total)
    }

    pub(super) async fn request(
        &self,
        requests: &AudioRequests<'_>,
        start: u64,
    ) -> Result<Response, String> {
        requests
            .get(self.url.clone())
            .header(RANGE, format!("bytes={start}-{}", self.end(start) - 1))
            .header(IF_RANGE, self.validator.1.clone())
            .send()
            .await
            .map_err(|error| error.to_string())
    }

    pub(super) fn matches(&self, response: &Response, start: u64) -> bool {
        let end = self.end(start);
        let headers = response.headers();
        response.url() == &self.url
            && headers.get(CONTENT_TYPE) == self.content_type.as_ref()
            && headers.get(&self.validator.0) == Some(&self.validator.1)
            && headers
                .get(CONTENT_ENCODING)
                .is_none_or(|encoding| encoding == "identity")
            && content_range(response)
                == Some(ContentRange {
                    start,
                    end: end - 1,
                    total: self.total,
                })
            && response
                .content_length()
                .is_none_or(|size| size == end - start)
    }
}

fn content_range(response: &Response) -> Option<ContentRange> {
    ContentRange::parse(response.headers().get(CONTENT_RANGE)?.to_str().ok()?)
}

fn strong_validator(headers: &HeaderMap) -> Option<(HeaderName, HeaderValue)> {
    if let Some(etag) = headers.get(ETAG) {
        let bytes = etag.as_bytes();
        return (bytes.len() >= 2 && bytes.starts_with(b"\"") && bytes.ends_with(b"\""))
            .then(|| (ETAG, etag.clone()));
    }

    // YouTube typically returns Last-Modified without an ETag. A gap between
    // Date and Last-Modified makes clock skew unlikely (RFC 9110 §8.8.2.2).
    let value = headers.get(LAST_MODIFIED)?;
    let modified = httpdate::parse_http_date(value.to_str().ok()?).ok()?;
    let date = httpdate::parse_http_date(headers.get(DATE)?.to_str().ok()?).ok()?;
    (date.duration_since(modified).ok()? >= Duration::from_secs(60))
        .then(|| (LAST_MODIFIED, value.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_a_strong_validator_before_combining_ranges() {
        let mut headers = HeaderMap::new();
        assert_eq!(strong_validator(&headers), None);

        headers.insert(
            LAST_MODIFIED,
            HeaderValue::from_static("Mon, 01 Jan 2024 00:00:00 GMT"),
        );
        headers.insert(
            DATE,
            HeaderValue::from_static("Mon, 01 Jan 2024 00:00:59 GMT"),
        );
        assert_eq!(strong_validator(&headers), None);

        headers.insert(
            DATE,
            HeaderValue::from_static("Mon, 01 Jan 2024 00:01:00 GMT"),
        );
        assert_eq!(
            strong_validator(&headers),
            Some((LAST_MODIFIED, headers[LAST_MODIFIED].clone()))
        );

        headers.insert(ETAG, HeaderValue::from_static("W/\"media\""));
        assert_eq!(strong_validator(&headers), None);

        headers.insert(ETAG, HeaderValue::from_static("\"media\""));
        assert_eq!(
            strong_validator(&headers),
            Some((ETAG, headers[ETAG].clone()))
        );
    }
}
