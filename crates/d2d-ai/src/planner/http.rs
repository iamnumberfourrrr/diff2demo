//! JSON POST for the HTTP planners, with retries on transient failures.
//!
//! Goes through `d2d_types::http::request` (curl). Its response headers carry `retry-after`, so a provider's
//! own backoff hint is honoured instead of guessing.

use std::thread;
use std::time::Duration;

use d2d_types::http::{Request, request};
use d2d_types::util::{Cancel, which};
use d2d_types::{Error, Result};
use serde_json::Value;

const MAX_RETRIES: u32 = 3;
/// A provider can ask for a long pause; cap it so one bad header cannot stall a demo for minutes.
const MAX_RETRY_AFTER_SECS: f64 = 30.0;
/// Whole-request limit. Planning a Demo over a large Change can take minutes, so this is generous.
const TIMEOUT_SECS: u64 = 600;

/// POST `body` as JSON to `url`. Retries 429 and 5xx (honouring `retry-after`, capped) and network errors
/// with exponential backoff. Other non-2xx statuses fail at once with the body in the message.
pub(crate) fn post_json(url: &str, headers: &[(String, String)], body: &Value, cancel: &Cancel) -> Result<Value> {
    // Checked once, up front: a missing curl cannot be fixed by retrying, so it must not be retried.
    if which("curl").is_none() {
        return Err(Error::new("curl is required to reach the planner API; install curl"));
    }
    let payload = serde_json::to_vec(body)?;
    let mut attempt = 0;
    loop {
        cancel.check()?;
        let req = Request {
            method: "POST".into(),
            url: url.into(),
            headers: headers.to_vec(),
            body: Some(payload.clone()),
            timeout_secs: TIMEOUT_SECS,
        };
        let resp = match request(&req) {
            Ok(resp) => resp,
            Err(err) => {
                if attempt >= MAX_RETRIES {
                    return Err(Error::new(format!("request to {url} failed: {}", err.0)));
                }
                sleep_cancellable(backoff_ms(attempt), cancel)?;
                attempt += 1;
                continue;
            }
        };
        if resp.ok() {
            return resp.json();
        }
        let transient = resp.status == 429 || resp.status >= 500;
        if transient && attempt < MAX_RETRIES {
            let wait = retry_after_ms(resp.header("retry-after")).unwrap_or_else(|| backoff_ms(attempt));
            sleep_cancellable(wait, cancel)?;
            attempt += 1;
            continue;
        }
        return Err(Error::new(format!("HTTP {} from {url}: {}", resp.status, resp.text())));
    }
}

/// 500 ms, then 1 s, then 2 s.
fn backoff_ms(attempt: u32) -> u64 {
    500u64 << attempt
}

/// `retry-after` is seconds. Like the TS `Number(header)`, anything that is not a positive number means
/// "no hint", so backoff applies.
fn retry_after_ms(header: Option<&str>) -> Option<u64> {
    let secs: f64 = header?.trim().parse().ok()?;
    if secs > 0.0 && secs.is_finite() {
        Some((secs.min(MAX_RETRY_AFTER_SECS) * 1000.0) as u64)
    } else {
        None
    }
}

/// Sleep in 100 ms slices so a cancel during a long backoff is seen promptly.
fn sleep_cancellable(ms: u64, cancel: &Cancel) -> Result<()> {
    let mut left = ms;
    while left > 0 {
        cancel.check()?;
        let step = left.min(100);
        thread::sleep(Duration::from_millis(step));
        left -= step;
    }
    cancel.check()
}
