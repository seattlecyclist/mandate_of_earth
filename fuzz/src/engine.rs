//! Engine inputs through the browser API (`engine_wasm::api::Session`): the same JSON
//! ops the site, the MCP App views and the earthciv plugin send. Covers map loading,
//! charters, policies, moment inputs, offers, stepping and log replay.
//!
//! Input: lines of `op<TAB>json`, at most [`MAX_OPS`]. The session starts with a small
//! grid map loaded and a 4-bloc match open, so most lines reach the engine. Every
//! reply must be JSON with exactly one of `ok` or `error`.

use std::sync::OnceLock;

use mandate_engine_wasm::api::Session;

use crate::MAX_INPUT;

/// Ops per input. `run_to_end` plays a whole match, so this bounds the time per input.
pub const MAX_OPS: usize = 24;

fn map_json() -> &'static str {
    static MAP: OnceLock<String> = OnceLock::new();
    MAP.get_or_init(|| {
        serde_json::to_string(&mandate_engine::testmap::grid(6, 5, 7)).expect("map json")
    })
}

fn check(reply: &str) {
    let v: serde_json::Value = serde_json::from_str(reply).expect("reply must be JSON");
    let o = v.as_object().expect("reply must be an object");
    assert!(
        o.len() == 1 && (o.contains_key("ok") || o.contains_key("error")),
        "reply must be ok or error: {reply}"
    );
}

/// Drive one session with untrusted ops.
pub fn engine_session(data: &[u8]) {
    if data.len() > MAX_INPUT {
        return;
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let mut s = Session::default();
    check(&s.call("load_map", map_json()));
    check(&s.call("new_match", r#"{"seed":1,"blocs":4}"#));
    for line in text.lines().take(MAX_OPS) {
        let (op, arg) = line.split_once('\t').unwrap_or((line, ""));
        check(&s.call(op, arg));
    }
}
