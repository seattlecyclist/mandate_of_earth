//! get_replay's season-by-season map, sized for a tool result.
//!
//! Full owner maps run to about 137,000 characters on the 142-region US map,
//! which with the signed log passes Claude's tool result limit. So the result
//! always carries `season_changes` (the first season in full, then only the
//! regions that changed hands) and the full `seasons` only while they are small.

use mandate_types::SeasonOwners;
use serde_json::{json, Map, Value};

/// Largest full `seasons` JSON still sent alongside the changes.
pub const FULL_MAX: usize = 40_000;

/// `{"season_changes": {start, changes}, "seasons"?: [...]}`.
pub fn seasons_payload(seasons: &[SeasonOwners]) -> Value {
    let mut changes = Vec::new();
    let mut prev: Option<&SeasonOwners> = None;
    for s in seasons {
        if let Some(p) = prev {
            let held: Map<String, Value> = s
                .owners
                .iter()
                .filter(|(r, o)| p.owners.get(*r) != Some(*o))
                .map(|(r, o)| (r.0.clone(), json!(o.0)))
                .collect();
            let lost: Vec<&str> = p
                .owners
                .keys()
                .filter(|r| !s.owners.contains_key(*r))
                .map(|r| r.0.as_str())
                .collect();
            let mut c = json!({"season": s.season, "owners": held});
            if !lost.is_empty() {
                c["lost"] = json!(lost);
            }
            changes.push(c);
        }
        prev = Some(s);
    }
    let mut v = json!({
        "season_changes": {"start": seasons.first(), "changes": changes},
    });
    let full = serde_json::to_string(seasons).unwrap_or_default();
    if full.len() <= FULL_MAX {
        v["seasons"] = json!(seasons);
    }
    v
}
