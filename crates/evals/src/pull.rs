//! Pull ended matches from the server's archive into a local corpus.
//!
//! Reads the match server's `match_logs` table (signed logs, exactly as
//! served in replays) and counts feedback filed about each match from
//! `feedback_reports`. Only the fields in [`Case`] are kept: no statement,
//! reason or report text, and player seats only carry their per-match
//! pseudonym, so a pulled corpus holds no personal data. Still, keep real
//! corpora out of git (`evals/local/` is ignored): the repo is public.

use crate::case::Case;
use crate::Res;
use postgres::{Client, NoTls};
use std::collections::BTreeMap;

fn db(e: postgres::Error) -> String {
    format!("archive: {}", e.code().map(|c| c.code()).unwrap_or("io"))
}

/// Most matches pulled in one call.
pub const MAX_PULL: i64 = 50_000;

/// Matches saved at or after `since` (unix seconds), oldest first, at most `limit`.
pub fn pull(url: &str, since: i64, limit: i64) -> Res<Vec<Case>> {
    let mut c = Client::connect(url, NoTls).map_err(db)?;
    let rows = c
        .query(
            "SELECT signed FROM match_logs WHERE saved_at >= to_timestamp($1::bigint) ORDER BY saved_at LIMIT $2",
            &[&since.clamp(0, 32_503_680_000), &limit.clamp(1, MAX_PULL)],
        )
        .map_err(db)?;
    let mut cases = rows
        .iter()
        .map(|r| Case::parse(r.get::<_, &str>(0)))
        .collect::<Res<Vec<Case>>>()?;
    let ids: Vec<String> = cases.iter().map(|c| c.match_id.clone()).collect();
    let mut kinds: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    // The feedback store may not exist yet on a fresh server.
    if let Ok(rows) = c.query(
        "SELECT match_id, report FROM feedback_reports WHERE match_id = ANY($1)",
        &[&ids],
    ) {
        for r in rows {
            let kind = serde_json::from_str::<serde_json::Value>(r.get::<_, &str>(1))
                .ok()
                .and_then(|v| {
                    v.get("kind")
                        .and_then(|k| k.as_str())
                        .map(str::to_lowercase)
                })
                .unwrap_or_else(|| "other".into());
            *kinds.entry(r.get(0)).or_default().entry(kind).or_default() += 1;
        }
    }
    for c in &mut cases {
        c.feedback = kinds.remove(&c.match_id).unwrap_or_default();
    }
    Ok(cases)
}
