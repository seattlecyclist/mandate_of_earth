//! What changed for a seat since its previous moment: `last_window_summary`
//! (cause and effect for the seasons the engine just played) and
//! `changed_regions` (the map as a diff, so a 142-region map is not resent
//! every moment).
//!
//! Each player keeps two snapshots per match: the moment now open and the one
//! before it. Asking again about the same moment gives the same answer.

use mandate_types::{MatchId, PlayerId};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_KEPT: usize = 8192;
const KEPT_FOR: Duration = Duration::from_secs(3600);
/// Engine events quoted in a summary, newest first.
const MAX_EVENTS: usize = 6;

/// What one moment showed the seat.
#[derive(Clone, Debug, Default)]
pub struct Snap {
    season: u64,
    regions: BTreeMap<String, Value>,
    rank: Option<u64>,
    treasury: Option<i64>,
    at_war: Vec<String>,
    held: BTreeMap<String, i64>,
}

impl Snap {
    /// Read a snapshot from a get_moment `situation` (`{context, digest}`).
    pub fn of(situation: &Value, me: &str) -> Snap {
        let (c, d) = (&situation["context"], &situation["digest"]);
        let regions: BTreeMap<String, Value> = c["regions"]
            .as_object()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let mut held = BTreeMap::new();
        for v in regions.values() {
            if let Some(s) = v.as_str() {
                *held.entry(s.to_owned()).or_insert(0) += 1;
            }
        }
        let rank = d["standings"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["seat"] == me))
            .and_then(|s| s["rank"].as_u64());
        Snap {
            season: d["season"].as_u64().unwrap_or(0),
            regions,
            rank,
            treasury: d["treasury"].as_i64(),
            at_war: c["at_war_with"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            held,
        }
    }
}

struct Kept {
    prev: Option<Snap>,
    cur: (String, Snap),
    at: Instant,
}

/// The two latest moment snapshots per player and match.
#[derive(Default)]
pub struct Since(Mutex<HashMap<(PlayerId, MatchId), Kept>>);

impl Since {
    /// Record the moment `key` showing `now`; returns the snapshot of the
    /// seat's previous moment, if the server saw one.
    pub fn saw(&self, p: &PlayerId, id: &MatchId, key: &str, now: Snap) -> Option<Snap> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let k = (p.clone(), id.clone());
        if let Some(x) = m.get_mut(&k) {
            if x.cur.0 != key {
                let old = std::mem::replace(&mut x.cur, (key.to_owned(), now));
                x.prev = Some(old.1);
            }
            x.at = Instant::now();
            return x.prev.clone();
        }
        if m.len() >= MAX_KEPT {
            m.retain(|_, x| x.at.elapsed() < KEPT_FOR);
            if m.len() >= MAX_KEPT {
                return None;
            }
        }
        let cur = (key.to_owned(), now);
        m.insert(
            k,
            Kept {
                prev: None,
                cur,
                at: Instant::now(),
            },
        );
        None
    }
}

/// Regions whose holder changed between `before` and `now` (id to new holder).
pub fn changed_regions(before: &Snap, now: &Snap) -> Map<String, Value> {
    now.regions
        .iter()
        .filter(|(k, v)| before.regions.get(*k) != Some(*v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// `last_window_summary`: what happened to `me` between `before` and `now`,
/// with the engine's own events as the causes.
pub fn summary(me: &str, before: &Snap, now: &Snap, events: &Value) -> Value {
    let holder = |s: &Snap, k: &str| s.regions.get(k).and_then(Value::as_str).map(str::to_owned);
    let (mut gained, mut lost) = (Vec::new(), Vec::new());
    for k in now.regions.keys() {
        let (was, is) = (holder(before, k), holder(now, k));
        if was == is {
            continue;
        }
        if is.as_deref() == Some(me) {
            gained.push(json!({"region": k, "from": was}));
        } else if was.as_deref() == Some(me) {
            lost.push(json!({"region": k, "to": is}));
        }
    }
    let seats: std::collections::BTreeSet<&String> =
        before.held.keys().chain(now.held.keys()).collect();
    let land: Map<String, Value> = seats
        .into_iter()
        .filter_map(|s| {
            let d =
                now.held.get(s).copied().unwrap_or(0) - before.held.get(s).copied().unwrap_or(0);
            (d != 0).then(|| (s.clone(), json!(d)))
        })
        .collect();
    let started: Vec<&String> = now
        .at_war
        .iter()
        .filter(|s| !before.at_war.contains(s))
        .collect();
    let ended: Vec<&String> = before
        .at_war
        .iter()
        .filter(|s| !now.at_war.contains(s))
        .collect();
    let treasury = now.treasury.zip(before.treasury).map(|(a, b)| a - b);

    let mut line = vec![format!("Since season {}:", before.season)];
    match (gained.len(), lost.len()) {
        (0, 0) => line.push("your land held steady".into()),
        (g, l) => line.push(format!("you gained {g} and lost {l} regions")),
    }
    if let (Some(a), Some(b)) = (before.rank, now.rank) {
        if a != b {
            line.push(format!("rank {a} to {b}"));
        }
    }
    if let Some(t) = treasury {
        line.push(format!("treasury {t:+}"));
    }
    if !started.is_empty() {
        line.push(format!("now at war with {}", join(&started)));
    }
    if !ended.is_empty() {
        line.push(format!("no longer at war with {}", join(&ended)));
    }
    let text = format!("{} {}.", line[0], line[1..].join(", "));
    let causes: Vec<Value> = events
        .as_array()
        .map(|a| a.iter().take(MAX_EVENTS).cloned().collect())
        .unwrap_or_default();
    json!({
        "since_season": before.season,
        "text": text,
        "regions_gained": gained,
        "regions_lost": lost,
        "land_change_by_seat": land,
        "rank": {"was": before.rank, "now": now.rank},
        "treasury_change": treasury,
        "wars_started": started,
        "wars_ended": ended,
        "causes": causes,
    })
}

fn join(v: &[&String]) -> String {
    v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
}

/// What get_moment says in place of the full map.
pub const CHANGED_NOTE: &str = "situation.context.changed_regions holds only the regions that changed hands since your previous moment (the season in last_window_summary). Keep the map you were given before; call get_moment with full_map true for every region.";
