//! Live counters for the admin console, fed by every operations log line
//! ([`crate::obs::line`]), so the console and `kamal app logs` always agree.
//! In memory only: they start again at zero when the server restarts (the
//! console says "since boot"). Durable history comes from Postgres instead
//! ([`crate::insights`]). Only the same fields the logs carry are seen here.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

/// Hours of per-hour series kept.
const HOURS: usize = 48;
/// Most distinct counter names kept (paths and tools are bounded, but be safe).
const MAX_KEYS: usize = 2_000;

/// Per-hour series, in the order the console draws them.
const SERIES: [&str; 8] = [
    "http",
    "http_5xx",
    "mcp",
    "mcp_errors",
    "spectate",
    "answered",
    "missed",
    "house_usd_micros",
];

#[derive(Default)]
struct Inner {
    since: u64,
    counts: BTreeMap<String, u64>,
    hours: VecDeque<(u64, [u64; SERIES.len()])>,
}

impl Inner {
    fn add(&mut self, key: String, n: u64) {
        if self.counts.len() < MAX_KEYS || self.counts.contains_key(&key) {
            *self.counts.entry(key).or_default() += n;
        }
    }

    fn hour(&mut self, now: u64, series: usize, n: u64) {
        let h = now / 3600 * 3600;
        if self.hours.back().is_none_or(|b| b.0 != h) {
            self.hours.push_back((h, [0; SERIES.len()]));
            while self.hours.len() > HOURS {
                self.hours.pop_front();
            }
        }
        if let Some(b) = self.hours.back_mut() {
            b.1[series] += n;
        }
    }
}

fn store() -> &'static Mutex<Inner> {
    static S: OnceLock<Mutex<Inner>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(Inner {
            since: now(),
            ..Inner::default()
        })
    })
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A request path with ids replaced, so counts group by route: `/v1/matches/{id}/spectate`.
pub fn route(path: &str) -> String {
    let mut out = Vec::new();
    let mut prev = "";
    for seg in path.split('/').take(6) {
        out.push(if prev == "matches" && !seg.is_empty() {
            "{id}"
        } else {
            seg
        });
        prev = seg;
    }
    out.join("/")
}

/// Count one log line. `fields` are the line's key/value pairs.
pub fn observe(kind: &str, fields: &[(&str, &dyn std::fmt::Display)]) {
    let get = |k: &str| {
        fields
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    };
    observe_at(kind, &get, now());
}

fn observe_at(kind: &str, get: &dyn Fn(&str) -> String, t: u64) {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    match kind {
        "http" => {
            let status = get("status");
            let r = route(&get("path"));
            s.hour(t, 0, 1);
            if status.starts_with('5') {
                s.hour(t, 1, 1);
            }
            if r.ends_with("/spectate") {
                s.hour(t, 4, 1);
            }
            s.add(
                format!("http.status.{}xx", &status[..1.min(status.len())]),
                1,
            );
            s.add(format!("http.route.{r}"), 1);
        }
        "mcp" => {
            let (tool, outcome) = (get("tool"), get("outcome"));
            let tool = if tool.is_empty() || tool == "-" {
                get("method")
            } else {
                tool
            };
            s.hour(t, 2, 1);
            if outcome != "ok" {
                s.hour(t, 3, 1);
                s.add(format!("mcp.error.{tool}"), 1);
            }
            s.add(format!("mcp.tool.{tool}"), 1);
            s.add(format!("mcp.outcome.{outcome}"), 1);
        }
        "moment" if get("event") == "closed" => {
            let source = get("source");
            s.hour(t, if source == "player" { 5 } else { 6 }, 1);
            s.add(format!("moment.{source}"), 1);
            if let Ok(after) = get("after_s").parse::<f64>() {
                s.add("moment.after_ms_total".into(), (after * 1000.0) as u64);
            }
        }
        "house" => {
            let outcome = get("outcome");
            let usd = get("usd").parse::<f64>().unwrap_or(0.0);
            let micros = (usd * 1e6).round() as u64;
            s.hour(t, 7, micros);
            s.add(format!("house.outcome.{outcome}"), 1);
            s.add("house.usd_micros".into(), micros);
            s.add("house.ms_total".into(), get("ms").parse().unwrap_or(0));
        }
        "match" => {
            let event = get("event");
            if event != "season" {
                s.add(format!("match.{event}"), 1);
            }
            if event == "end" {
                s.add(format!("match.path.{}", get("path")), 1);
            }
        }
        "admin" => s.add(format!("admin.{}", get("outcome")), 1),
        _ => {}
    }
}

/// Everything counted since boot, as JSON for the console.
pub fn snapshot() -> Value {
    let s = store().lock().unwrap_or_else(|e| e.into_inner());
    let hours: Vec<Value> = s
        .hours
        .iter()
        .map(|(h, v)| {
            let mut o = serde_json::Map::new();
            o.insert("t".into(), json!(h));
            for (name, n) in SERIES.iter().zip(v) {
                o.insert((*name).into(), json!(n));
            }
            Value::Object(o)
        })
        .collect();
    json!({ "since": s.since, "counts": s.counts, "hours": hours })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_group_match_ids() {
        assert_eq!(
            route("/v1/matches/us-17-3/spectate"),
            "/v1/matches/{id}/spectate"
        );
        assert_eq!(route("/v1/auth/verify"), "/v1/auth/verify");
    }

    #[test]
    fn lines_become_counts_and_hourly_series() {
        let f = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map_or(String::new(), |(_, v)| v.to_string())
            }
        };
        let t = 7_200 * 1000;
        observe_at(
            "http",
            &f(&[("path", "/v1/matches/a/spectate"), ("status", "200")]),
            t,
        );
        observe_at(
            "mcp",
            &f(&[("tool", "get_moment"), ("outcome", "tool_error")]),
            t,
        );
        observe_at(
            "moment",
            &f(&[("event", "closed"), ("source", "deadline")]),
            t,
        );
        observe_at(
            "house",
            &f(&[("outcome", "model"), ("usd", "0.0125"), ("ms", "900")]),
            t,
        );
        let v = snapshot();
        let c = &v["counts"];
        assert!(c["http.route./v1/matches/{id}/spectate"].as_u64() >= Some(1));
        assert!(c["mcp.error.get_moment"].as_u64() >= Some(1));
        assert!(c["moment.deadline"].as_u64() >= Some(1));
        assert!(c["house.usd_micros"].as_u64() >= Some(12_500));
        let h = v["hours"].as_array().unwrap();
        let hr = h.iter().find(|x| x["t"] == json!(t)).unwrap();
        assert!(hr["spectate"].as_u64() >= Some(1) && hr["missed"].as_u64() >= Some(1));
    }
}
