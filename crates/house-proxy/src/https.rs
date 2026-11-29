//! HTTPS [`Transport`] to the Messages API (rustls, no OpenSSL). Holds the [`ApiKey`]; the key is
//! only placed in the auth header and never appears in errors, logs or `Debug`.

use std::time::Duration;

use crate::anthropic::Transport;
use crate::backend::{ApiKey, BackendError};

/// Default Messages API endpoint.
pub const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
const API_VERSION: &str = "2023-06-01";

/// Transport over `ureq`.
pub struct HttpsTransport {
    key: ApiKey,
    endpoint: String,
    agent: ureq::Agent,
    backoff: Duration,
}

impl std::fmt::Debug for HttpsTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpsTransport")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl HttpsTransport {
    /// Transport to the default endpoint with a 30-second overall timeout.
    pub fn new(key: ApiKey) -> Self {
        Self::with_endpoint(key, ENDPOINT)
    }

    /// Transport to another endpoint (a local stub in tests).
    pub fn with_endpoint(key: ApiKey, endpoint: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self {
            key,
            endpoint: endpoint.to_owned(),
            agent,
            backoff: Duration::from_millis(500),
        }
    }
}

impl Transport for HttpsTransport {
    /// Tries up to three times, backing off on rate limits, server errors and connection failures.
    fn post(&self, body: &str) -> Result<String, BackendError> {
        let mut last = BackendError("no attempt".into());
        for attempt in 0..3u32 {
            if attempt > 0 {
                std::thread::sleep(self.backoff * attempt);
            }
            match self.post_once(body) {
                Ok(t) => return Ok(t),
                Err((e, retry)) if retry => last = e,
                Err((e, _)) => return Err(e),
            }
        }
        Err(last)
    }
}

impl HttpsTransport {
    /// Shorten the retry wait (tests).
    pub fn with_backoff(mut self, d: Duration) -> Self {
        self.backoff = d;
        self
    }

    fn post_once(&self, body: &str) -> Result<String, (BackendError, bool)> {
        let mut resp = self
            .agent
            .post(&self.endpoint)
            .header("x-api-key", self.key.expose())
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .send(body)
            // Transport errors can echo request details; keep only the kind.
            .map_err(|e| {
                (
                    BackendError(format!("request failed: {}", error_kind(&e))),
                    true,
                )
            })?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err((
                BackendError(format!("http status {status}")),
                status == 429 || status >= 500,
            ));
        }
        resp.body_mut()
            .read_to_string()
            .map_err(|_| (BackendError("could not read reply".into()), false))
    }
}

fn error_kind(e: &ureq::Error) -> &'static str {
    match e {
        ureq::Error::Timeout(_) => "timeout",
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => "connection",
        ureq::Error::Tls(_) => "tls",
        _ => "other",
    }
}
