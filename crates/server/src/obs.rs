//! Operations logs: one `logfmt` line on stderr per HTTP request and per MCP
//! call, read with `kamal app logs`. Lines carry only methods, paths without
//! query strings, statuses, sizes, durations, tool names and match and seat ids:
//! never tokens, emails, client addresses or player text. `MOE_LOG=off` turns
//! them off.

use std::fmt::Write as _;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{header, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mandate_types::services::MatchService;
use mandate_types::{MatchId, PlayerId};

static OFF: AtomicBool = AtomicBool::new(false);

/// Read `MOE_LOG` once at startup: `off` silences the operations logs.
pub fn init() {
    let off = std::env::var("MOE_LOG").is_ok_and(|v| v.eq_ignore_ascii_case("off"));
    OFF.store(off, Ordering::Relaxed);
}

/// Write one line: `info <kind> key=value ...`. Values are cleaned, so a
/// caller-chosen string cannot add fields or lines.
pub fn line(kind: &str, fields: &[(&str, &dyn std::fmt::Display)]) {
    crate::stats::observe(kind, fields);
    if OFF.load(Ordering::Relaxed) {
        return;
    }
    let mut s = format!("info {kind}");
    for (k, v) in fields {
        let _ = write!(s, " {k}={}", clean(&v.to_string()));
    }
    eprintln!("{s}");
}

/// Keep a value to 160 safe characters; anything else becomes `_`, empty becomes `-`.
pub fn clean(v: &str) -> String {
    let ok = |c: char| c.is_ascii_alphanumeric() || "/._-:,{}".contains(c);
    let s: String = v
        .chars()
        .take(160)
        .map(|c| if ok(c) { c } else { '_' })
        .collect();
    if s.is_empty() {
        "-".into()
    } else {
        s
    }
}

/// Milliseconds since `t`, to one decimal.
fn ms(t: Instant) -> String {
    format!("{:.1}", t.elapsed().as_secs_f64() * 1000.0)
}

/// Middleware: one `http` line per request, except the health check and
/// `/mcp` requests that passed the token check (those get an `mcp` line).
pub async fn http(req: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let res = next.run(req).await;
    let mcp_line = path.starts_with("/mcp") && res.status().as_u16() < 400;
    if path != "/healthz" && !mcp_line {
        let bytes = res
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("stream")
            .to_owned();
        line(
            "http",
            &[
                ("method", &method),
                ("path", &path),
                ("status", &res.status().as_u16()),
                ("ms", &ms(start)),
                ("bytes", &bytes),
            ],
        );
    }
    res
}

/// What a JSON-RPC request asked for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Call {
    /// JSON-RPC method, such as `tools/call`.
    pub method: String,
    /// Tool name, for `tools/call`.
    pub tool: Option<String>,
    /// The `match_id` argument, when the tool takes one.
    pub match_id: Option<String>,
}

impl Call {
    /// Read the method, tool and match id; never keeps any other argument.
    pub fn parse(body: &[u8]) -> Call {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
            return Call {
                method: "unparsed".into(),
                ..Call::default()
            };
        };
        let s = |p: &str| v.pointer(p).and_then(|x| x.as_str()).map(str::to_owned);
        Call {
            method: s("/method").unwrap_or_else(|| "batch".into()),
            tool: s("/params/name"),
            match_id: s("/params/arguments/match_id"),
        }
    }
}

/// Middleware inside the token check on `/mcp`: one `mcp` line per request,
/// written when the response body has been sent, with the tool's outcome.
pub async fn mcp(
    State(matches): State<Arc<dyn MatchService + Send + Sync>>,
    req: Request,
    next: Next,
) -> Response {
    let start = Instant::now();
    let player = req.extensions().get::<PlayerId>().cloned();
    let (call, req) = if req.method() == Method::POST {
        let (parts, body) = req.into_parts();
        let Ok(bytes) = axum::body::to_bytes(body, crate::MCP_MAX_BODY).await else {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        };
        (
            Call::parse(&bytes),
            Request::from_parts(parts, Body::from(bytes)),
        )
    } else {
        let method = format!("http-{}", req.method());
        (
            Call {
                method,
                ..Call::default()
            },
            req,
        )
    };
    let seat = match (&call.match_id, &player) {
        // An ended match is looked up in the log store (blocking Postgres),
        // which must never run on an async worker.
        (Some(m), Some(p)) => {
            let (ms, id, p) = (matches.clone(), MatchId(m.clone()), p.clone());
            tokio::task::spawn_blocking(move || ms.seat_of(&id, &p))
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten()
                .map(|s| s.0)
        }
        _ => None,
    };
    let res = next.run(req).await;
    let status = res.status().as_u16();
    let (parts, body) = res.into_parts();
    let tap = Tap {
        inner: body,
        tail: Vec::new(),
        found: Found::default(),
        bytes: 0,
        done: Some(Box::new(move |found: Found, bytes: usize| {
            let outcome = if found.rpc_error {
                "rpc_error"
            } else if found.tool_error {
                "tool_error"
            } else if status >= 400 {
                "refused"
            } else {
                "ok"
            };
            let round = match call.tool.as_deref() {
                Some("submit_moment") => Some("propose"),
                Some("answer_offers") => Some("respond"),
                // Red Phone: the human picked a card or sent an order.
                Some("command") => Some("command"),
                _ => None,
            };
            if let (true, Some(r), Some(m), Some(s)) =
                (outcome == "ok", round, &call.match_id, &seat)
            {
                crate::watch::note_answer(m, s, r);
            }
            let none = String::from("-");
            line(
                "mcp",
                &[
                    ("method", &call.method),
                    ("tool", call.tool.as_ref().unwrap_or(&none)),
                    ("match", call.match_id.as_ref().unwrap_or(&none)),
                    ("seat", seat.as_ref().unwrap_or(&none)),
                    ("status", &status),
                    ("outcome", &outcome),
                    ("ms", &ms(start)),
                    ("bytes", &bytes),
                ],
            );
        })),
    };
    Response::from_parts(parts, Body::new(tap))
}

/// Markers seen in a JSON-RPC response.
#[derive(Debug, Default, Clone, Copy)]
struct Found {
    tool_error: bool,
    rpc_error: bool,
}

type Done = Box<dyn FnOnce(Found, usize) + Send>;

/// Passes the body through unchanged, looking for error markers on the way
/// (across chunk edges), and reports once when the body is finished or dropped.
struct Tap {
    inner: Body,
    tail: Vec<u8>,
    found: Found,
    bytes: usize,
    done: Option<Done>,
}

const TOOL_ERROR: &[u8] = br#""isError":true"#;
const RPC_ERROR: &[u8] = br#""error":{"#;

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

impl Tap {
    fn scan(&mut self, chunk: &Bytes) {
        self.bytes += chunk.len();
        let mut buf = std::mem::take(&mut self.tail);
        buf.extend_from_slice(chunk);
        self.found.tool_error |= contains(&buf, TOOL_ERROR);
        self.found.rpc_error |= contains(&buf, RPC_ERROR);
        let keep = buf.len().min(TOOL_ERROR.len());
        self.tail = buf[buf.len() - keep..].to_vec();
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        if let Some(done) = self.done.take() {
            done(self.found, self.bytes);
        }
    }
}

impl http_body::Body for Tap {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(chunk) = frame.data_ref() {
                    let chunk = chunk.clone();
                    self.scan(&chunk);
                }
            }
            Poll::Ready(None) | Poll::Ready(Some(Err(_))) => {
                if let Some(done) = self.done.take() {
                    done(self.found, self.bytes);
                }
            }
            Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_only_method_tool_and_match() {
        let c = Call::parse(
            br#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"submit_moment","arguments":{"match_id":"m-7","answer":"secret plan"}}}"#,
        );
        assert_eq!(
            c,
            Call {
                method: "tools/call".into(),
                tool: Some("submit_moment".into()),
                match_id: Some("m-7".into()),
            }
        );
        assert_eq!(Call::parse(b"nope").method, "unparsed");
    }

    #[test]
    fn clean_cannot_add_fields_or_lines() {
        assert_eq!(clean("a b=c\nd,e"), "a_b_c_d,e");
        assert_eq!(clean(""), "-");
        assert_eq!(clean(&"x".repeat(200)).len(), 160);
    }

    #[tokio::test]
    async fn tap_finds_errors_across_chunks_and_reports_once() {
        use http_body_util::BodyExt;
        let (tx, rx) = std::sync::mpsc::channel();
        let chunks: Vec<Result<Bytes, std::io::Error>> = vec![
            Ok(Bytes::from_static(b"data: {\"result\":{\"isErr")),
            Ok(Bytes::from_static(b"or\":true}}\n\n")),
        ];
        let tap = Tap {
            inner: Body::from_stream(futures_util::stream::iter(chunks)),
            tail: Vec::new(),
            found: Found::default(),
            bytes: 0,
            done: Some(Box::new(move |f: Found, n| {
                tx.send((f.tool_error, f.rpc_error, n)).unwrap()
            })),
        };
        let out = Body::new(tap).collect().await.unwrap().to_bytes();
        assert_eq!(out.len(), 35);
        assert_eq!(rx.try_recv().unwrap(), (true, false, 35));
        assert!(rx.try_recv().is_err());
    }
}
