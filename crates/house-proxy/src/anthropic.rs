//! Messages-API backend: builds the request body, parses the reply, and leaves the HTTPS call to a
//! [`Transport`]. The transport holds the [`crate::ApiKey`]; this layer never sees it.
//!
//! The agents crate sends a JSON request string (`call`, `system`, `user`, `tool`, `max_output`).
//! `system` goes out as a cached block, `user` as the message, and `tool` as the only tool with
//! `tool_choice` forcing it, so output is schema-shaped. The tool call's `input` is returned as text.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::backend::{Backend, BackendError, Response, Usage};
use crate::config::Model;

/// Sends a JSON body to the Messages API and returns the JSON reply. Implementations add the
/// auth and version headers and must not log the body or key.
pub trait Transport: Send + Sync {
    /// POST `body`, returning the response body on HTTP 200 and an error otherwise.
    fn post(&self, body: &str) -> Result<String, BackendError>;
}

impl<T: Transport + ?Sized> Transport for std::sync::Arc<T> {
    fn post(&self, body: &str) -> Result<String, BackendError> {
        (**self).post(body)
    }
}

/// Request as encoded by the agents crate.
#[derive(Debug, Deserialize)]
pub struct AgentCall {
    /// System text (rules and persona prefix); cached.
    pub system: String,
    /// Per-moment text (untrusted text already fenced).
    pub user: String,
    /// Forced tool: `name`, `description`, `input_schema`.
    pub tool: Value,
}

/// Model ids sent to the API, indexed Haiku, Sonnet, Opus.
pub const MODEL_IDS: [&str; 3] = ["claude-haiku-5-5", "claude-sonnet-5-5", "claude-opus-5-5"];

/// Backend over a [`Transport`].
pub struct AnthropicBackend<T: Transport> {
    transport: T,
}

impl<T: Transport> AnthropicBackend<T> {
    /// Wrap a transport.
    pub fn new(transport: T) -> Self {
        Self { transport }
    }
}

/// Build the request body for a call.
pub fn build_body(model: Model, call: &AgentCall, max_out: u32) -> Result<String, BackendError> {
    let name = call
        .tool
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| BackendError("tool has no name".into()))?;
    let body = json!({
        "model": MODEL_IDS[model as usize],
        "max_tokens": max_out,
        "system": [{"type": "text", "text": call.system, "cache_control": {"type": "ephemeral"}}],
        "messages": [{"role": "user", "content": call.user}],
        "tools": [call.tool],
        "tool_choice": {"type": "tool", "name": name},
    });
    Ok(body.to_string())
}

/// Parse a Messages-API reply into text and usage. A missing or empty tool call gives empty text with the real usage, so the caller bills it and falls back.
pub fn parse_response(reply: &str) -> Result<Response, BackendError> {
    let v: Value =
        serde_json::from_str(reply).map_err(|_| BackendError("reply is not JSON".into()))?;
    let stop = v
        .get("stop_reason")
        .and_then(Value::as_str)
        .unwrap_or("none");
    let kinds: Vec<&str> = v
        .get("content")
        .and_then(Value::as_array)
        .map(|bs| {
            bs.iter()
                .filter_map(|b| b.get("type").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let input = v
        .get("content")
        .and_then(Value::as_array)
        .and_then(|blocks| {
            blocks
                .iter()
                .find(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
        })
        .and_then(|b| b.get("input"))
        .filter(|i| i.as_object().is_some_and(|o| !o.is_empty()));
    if input.is_none() && v.get("usage").is_none() {
        return Err(BackendError("reply has no tool call".into()));
    }
    if input.is_none() {
        // Name the stop reason and block kinds (never the content) so empty replies are diagnosable.
        // The provider billed this call, so usage is still returned and the caller settles it.
        eprintln!(
            "warn house-proxy empty reply: stop_reason={stop} blocks={kinds:?} out={}",
            v.pointer("/usage/output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        );
    }
    if input.is_some() && stop != "tool_use" {
        eprintln!("warn house-proxy unusual stop_reason={stop} blocks={kinds:?}");
    }
    let n = |k: &str| {
        v.pointer(&format!("/usage/{k}"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    Ok(Response {
        text: input.map(Value::to_string).unwrap_or_default(),
        usage: Usage {
            input: n("input_tokens"),
            output: n("output_tokens"),
            cache_read: n("cache_read_input_tokens"),
            cache_write: n("cache_creation_input_tokens"),
        },
    })
}

impl<T: Transport> Backend for AnthropicBackend<T> {
    fn call(&self, model: Model, prompt: &str, max_out: u32) -> Result<Response, BackendError> {
        let call: AgentCall = serde_json::from_str(prompt)
            .map_err(|_| BackendError("prompt is not an agent request".into()))?;
        parse_response(&self.transport.post(&build_body(model, &call, max_out)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::parse_response;

    #[test]
    fn empty_replies_keep_usage_and_have_no_text() {
        let max = r#"{"stop_reason":"max_tokens","content":[{"type":"thinking"}],"usage":{"input_tokens":900,"output_tokens":0}}"#;
        let r = parse_response(max).unwrap();
        assert!(r.text.is_empty() && r.usage.input == 900);
        let empty = r#"{"stop_reason":"tool_use","content":[{"type":"tool_use","input":{}}],"usage":{"output_tokens":2}}"#;
        assert!(parse_response(empty).unwrap().text.is_empty());
        let ok = r#"{"stop_reason":"tool_use","content":[{"type":"tool_use","input":{"a":1}}],"usage":{"output_tokens":5}}"#;
        assert_eq!(parse_response(ok).unwrap().usage.output, 5);
    }
}
