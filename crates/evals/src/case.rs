//! Archived matches and corpora (JSON Lines, one match per line).
//!
//! A line is either the match server's `Record` JSON, or its `SignedLog`
//! (`{"key_id","body","sig"}`), whose `body` is the record. Unknown fields are
//! ignored, so newer records still load. No personal data: player seats carry
//! only a per-match pseudonym, plus (in pulled corpora) a keyed player key.

use crate::Res;
use mandate_engine::{Map, MatchLog, Outcome, Standing, Tuning};
use mandate_types::SeatKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Who sat in a seat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatCase {
    /// Seat name (`red`, `blue`, ...).
    pub seat: String,
    /// Player agent, house agent or autopilot.
    pub kind: SeatKind,
    /// Persona or scripted seat key (`steward`, `baseline`, ...).
    #[serde(default)]
    pub persona: Option<String>,
    /// Per-match pseudonym, for player seats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    /// Stable keyed id for the same player across matches. Only a pull fills
    /// it, from the server's private link table; it is never in a served
    /// replay, and a corpus holding it stays out of git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_key: Option<String>,
}

/// How one seat's moment was decided. Its statement and reason are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MomentCase {
    /// Seasons completed when it opened.
    pub season: u32,
    /// Seat.
    pub seat: String,
    /// `player`, `model`, `scripted`, `failed` or `deadline`.
    pub source: String,
    /// `propose` or `respond`.
    #[serde(default)]
    pub round: String,
    /// Micro-dollars of house fund spent.
    #[serde(default)]
    pub cost_micros: u64,
}

/// One archived match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    /// Match id.
    pub match_id: String,
    /// Country map id.
    pub country: String,
    /// Seats in bloc order.
    pub seats: Vec<SeatCase>,
    /// How each moment was decided, without text (empty for synthetic matches).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moments: Vec<MomentCase>,
    /// The engine log: seed, inputs, season hashes.
    pub engine: MatchLog,
    /// Build that played it.
    #[serde(default)]
    pub build: String,
    /// Rules constants it was played under, when recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<Tuning>,
    /// Recorded early victory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// Recorded final standings (empty in logs from before they were kept).
    #[serde(default)]
    pub standings: Vec<Standing>,
    /// Feedback reports filed about the match, by kind (`bug`, `balance`, ...).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub feedback: BTreeMap<String, u32>,
}

impl Case {
    /// Parse one corpus line: a record or a signed log.
    pub fn parse(line: &str) -> Res<Case> {
        let v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let v = match v.get("body").and_then(|b| b.as_str()) {
            Some(body) => serde_json::from_str(body).map_err(|e| format!("body: {e}"))?,
            None => v,
        };
        serde_json::from_value(v).map_err(|e| e.to_string())
    }

    /// Recorded winner: the early victor, else first place.
    pub fn winner(&self) -> Option<u8> {
        self.outcome
            .map(|o| o.winner)
            .or_else(|| self.standings.iter().find(|s| s.place == 1).map(|s| s.bloc))
    }
}

/// Read a corpus file, skipping blank lines. Errors name the line.
pub fn read(path: &str) -> Res<Vec<Case>> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| Case::parse(l).map_err(|e| format!("{path}:{}: {e}", i + 1)))
        .collect()
}

/// Write a corpus file.
pub fn write(path: &str, cases: &[Case]) -> Res<()> {
    let mut out = String::new();
    for c in cases {
        out += &serde_json::to_string(c).map_err(|e| e.to_string())?;
        out.push('\n');
    }
    std::fs::write(path, out).map_err(|e| format!("write {path}: {e}"))
}

/// Maps by id, loaded from `grid:WxH:SEED` specs or adapter JSON files.
#[derive(Default)]
pub struct Maps(BTreeMap<String, Arc<Map>>);

impl Maps {
    /// Load comma-separated map specs.
    pub fn load(specs: &str) -> Res<Maps> {
        let mut m = BTreeMap::new();
        for s in specs.split(',').filter(|s| !s.is_empty()) {
            let map = mandate_cli::maps::load(s.trim())?;
            m.insert(map.id.clone(), map);
        }
        Ok(Maps(m))
    }

    /// Every loaded map.
    pub fn all(&self) -> Vec<Arc<Map>> {
        self.0.values().cloned().collect()
    }

    /// The map a case was played on, and whether it is the same edition.
    pub fn get(&self, c: &Case) -> Res<(Arc<Map>, bool)> {
        let map = self
            .0
            .get(&c.engine.map_id)
            .ok_or(format!("no map {:?} loaded (--maps)", c.engine.map_id))?;
        Ok((map.clone(), map.hash == c.engine.map_hash))
    }
}
