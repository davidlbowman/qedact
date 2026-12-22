use std::time::{Duration, Instant};

use http::{Client, Headers, Response, Url};
use otlp::Signal;
use telemetry::metrics::Metrics;

use crate::metrics::{UPSTREAM_DURATION, UPSTREAM_ERRORS};

const RETRYABLE_STATUSES: [u16; 4] = [429, 502, 503, 504];

pub struct Upstream {
    client: Client,
    base_path: String,
    headers: Headers,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Delivered,
    RetryLater { at_least: Option<Duration> },
    Rejected,
}

impl Upstream {
    pub fn new(client: Client, url: &Url, extra_headers: Headers) -> Upstream {
        let mut headers = extra_headers;
        headers.add("Content-Type", "application/x-protobuf");
        headers.add("Content-Encoding", "gzip");
        Upstream { client, base_path: url.path.trim_end_matches('/').to_string(), headers }
    }

    pub fn send(&self, signal: Signal, gzipped_body: &[u8], metrics: &Metrics) -> Result<Response, String> {
        let started = Instant::now();
        let path = format!("{}/v1/{}", self.base_path, signal.name());
        let result = self.client.send("POST", &path, &self.headers, gzipped_body).map_err(|error| error.to_string());
        metrics.record_duration(&UPSTREAM_DURATION, &[("signal", signal.name())], started.elapsed());
        if let Some(failure) = failure_label(&result) {
            metrics.add(&UPSTREAM_ERRORS, &[("signal", signal.name()), ("status", &failure)], 1.0);
        }
        result
    }
}

pub fn is_success(http_status: u16) -> bool {
    http_status / 100 == 2
}

pub fn failure_label(result: &Result<Response, String>) -> Option<String> {
    match result {
        Ok(response) if is_success(response.status) => None,
        Ok(response) => Some(response.status.to_string()),
        Err(_) => Some("connection".to_string()),
    }
}

pub fn verdict(result: &Result<Response, String>) -> Verdict {
    match result {
        Ok(response) if is_success(response.status) => Verdict::Delivered,
        Ok(response) if RETRYABLE_STATUSES.contains(&response.status) => Verdict::RetryLater { at_least: retry_after(response) },
        Ok(_) => Verdict::Rejected,
        Err(_) => Verdict::RetryLater { at_least: None },
    }
}

fn retry_after(response: &Response) -> Option<Duration> {
    let seconds: u64 = response.headers.get("Retry-After")?.trim().parse().ok()?;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, retry_after: Option<&str>) -> Result<Response, String> {
        let mut response = Response::text(status, "");
        if let Some(seconds) = retry_after {
            response.headers.add("Retry-After", seconds);
        }
        Ok(response)
    }

    #[test]
    fn retries_what_the_collector_retries_and_drops_the_rest() {
        assert_eq!(verdict(&answer(200, None)), Verdict::Delivered);
        assert_eq!(verdict(&answer(503, Some("7"))), Verdict::RetryLater { at_least: Some(Duration::from_secs(7)) });
        assert_eq!(verdict(&answer(429, Some("a date"))), Verdict::RetryLater { at_least: None });
        assert_eq!(verdict(&Err("refused".to_string())), Verdict::RetryLater { at_least: None });
        assert_eq!(verdict(&answer(400, None)), Verdict::Rejected);
        assert_eq!(verdict(&answer(413, None)), Verdict::Rejected);
        assert_eq!(failure_label(&answer(502, None)).as_deref(), Some("502"));
        assert_eq!(failure_label(&Err("refused".to_string())).as_deref(), Some("connection"));
    }
}
