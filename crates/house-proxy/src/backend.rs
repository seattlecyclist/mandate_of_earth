//! Model backends. The real HTTP backend plugs in behind [`Backend`]; tests use [`MockBackend`].

use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::Model;

/// Token usage reported by a backend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Uncached input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Input tokens read from the prompt cache.
    pub cache_read: u64,
    /// Input tokens written to the prompt cache.
    pub cache_write: u64,
}

/// A backend answer.
#[derive(Debug, Clone)]
pub struct Response {
    /// Answer text.
    pub text: String,
    /// Usage to bill.
    pub usage: Usage,
}

/// Backend failure. Carries no secrets.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("backend error: {0}")]
pub struct BackendError(pub String);

/// Something that can answer a prompt.
pub trait Backend: Send + Sync {
    /// Call the model.
    fn call(
        &self,
        model: Model,
        prompt: &str,
        max_output_tokens: u32,
    ) -> Result<Response, BackendError>;
}

/// API key, read from the environment at run time. `Debug` is redacted and there is no `Serialize`.
#[derive(Clone)]
pub struct ApiKey(String);

impl ApiKey {
    /// Read the key from an environment variable (set from the secret store on the server).
    pub fn from_env(var: &str) -> Result<Self, BackendError> {
        match std::env::var(var) {
            Ok(v) if !v.trim().is_empty() => Ok(Self(v.trim().to_owned())),
            _ => Err(BackendError(format!("{var} is not set"))),
        }
    }

    /// The secret, for building the auth header only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

/// Deterministic backend: ~4 chars per token, fixed reply, optional failure, no network.
#[derive(Debug)]
pub struct MockBackend {
    /// Reply text.
    pub reply: String,
    /// Output tokens billed per call.
    pub output_tokens: u64,
    /// Cached share of the prompt, in percent.
    pub cache_percent: u64,
    /// When true every call fails.
    pub fail: bool,
    calls: AtomicU64,
}

impl Default for MockBackend {
    fn default() -> Self {
        Self {
            reply: r#"{"mock":true}"#.into(),
            output_tokens: 200,
            cache_percent: 80,
            fail: false,
            calls: AtomicU64::new(0),
        }
    }
}

impl MockBackend {
    /// A backend whose every call fails.
    pub fn failing() -> Self {
        Self {
            fail: true,
            ..Self::default()
        }
    }

    /// Calls made so far.
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Backend for MockBackend {
    fn call(&self, _: Model, prompt: &str, max_out: u32) -> Result<Response, BackendError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err(BackendError("mock failure".into()));
        }
        let toks = (prompt.len() as u64).div_ceil(4);
        let cached = toks * self.cache_percent / 100;
        Ok(Response {
            text: self.reply.clone(),
            usage: Usage {
                input: toks - cached,
                output: self.output_tokens.min(u64::from(max_out)),
                cache_read: cached,
                cache_write: 0,
            },
        })
    }
}
