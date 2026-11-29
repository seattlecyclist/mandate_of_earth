//! Regression evals: play an archived corpus on a candidate build and rules,
//! and report what changed against what really happened.
//!
//! Exact replay is only expected under the recorded rules (same log version
//! and tuning hash); a divergence there is a determinism bug. Under new rules
//! every match is re-simulated counterfactually instead (same seed, charters
//! and, for player seats, the same logged answers), so the report shows how
//! the change would have played out on real games.

use crate::case::{Case, Maps};
use crate::fun::{self, MatchFun, Summary};
use crate::sim::{self, Mode};
use crate::Res;
use mandate_engine::game::LOG_VERSION;
use mandate_engine::Tuning;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

/// One match, recorded against candidate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CaseDiff {
    /// Match id.
    pub id: String,
    /// `ok`, `diverged at season N`, or `new rules` when exact replay does not apply.
    pub exact: String,
    /// Recorded winner and candidate winner.
    pub winner: (Option<u8>, u8),
    /// Recorded path and candidate path.
    pub path: (String, String),
    /// Mean absolute change in final score per bloc (0 if not recorded).
    pub score_shift: f64,
}

/// The whole report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Per match.
    pub cases: Vec<CaseDiff>,
    /// Matches played under the recorded rules, so exact replay applies.
    pub same_rules: usize,
    /// Determinism failures: exact replays under the recorded rules that diverged.
    pub divergences: usize,
    /// Share of matches with a different winner.
    pub winner_changed: f64,
    /// Path shares as recorded.
    pub recorded_paths: BTreeMap<String, f64>,
    /// Fun and balance of the candidate.
    pub candidate: Summary,
    /// Per-match fun profiles of the candidate.
    pub profiles: Vec<MatchFun>,
}

/// Run the corpus on `tuning` (the current build's rules when `None` is recorded).
pub fn run(cases: &[Case], maps: &Maps, tuning: Arc<Tuning>, mode: Mode) -> Res<Report> {
    let mut diffs = vec![];
    let mut profiles = vec![];
    let mut recorded: BTreeMap<String, f64> =
        fun::PATHS.iter().map(|p| (p.to_string(), 0.0)).collect();
    for c in cases {
        let (map, same_map) = maps.get(c)?;
        let same_rules =
            same_map && c.engine.version == LOG_VERSION && c.engine.tuning_hash == tuning.hash();
        let exact = if same_rules {
            match sim::run(c, map.clone(), tuning.clone(), Mode::Exact)?.diverged_at {
                None => "ok".to_string(),
                Some(s) => format!("diverged at season {s}"),
            }
        } else {
            "new rules".to_string()
        };
        let (t, f) = fun::measure(c, map, tuning.clone(), mode)?;
        let rec_path = c
            .outcome
            .map_or("Score".into(), |o| format!("{:?}", o.path));
        *recorded.entry(rec_path.clone()).or_default() += 1.0;
        let score_shift = if c.standings.is_empty() {
            0.0
        } else {
            let got = |b: u8| {
                t.standings
                    .iter()
                    .find(|s| s.bloc == b)
                    .map_or(0.0, |s| s.score.to_f64())
            };
            c.standings
                .iter()
                .map(|s| (s.score.to_f64() - got(s.bloc)).abs())
                .sum::<f64>()
                / c.standings.len() as f64
        };
        diffs.push(CaseDiff {
            id: c.match_id.clone(),
            exact,
            winner: (c.winner(), t.winner()),
            path: (rec_path, t.path()),
            score_shift,
        });
        profiles.push(f);
    }
    let n = diffs.len().max(1) as f64;
    recorded.values_mut().for_each(|v| *v /= n);
    Ok(Report {
        same_rules: diffs.iter().filter(|d| d.exact != "new rules").count(),
        divergences: diffs
            .iter()
            .filter(|d| d.exact.starts_with("diverged"))
            .count(),
        winner_changed: diffs
            .iter()
            .filter(|d| d.winner.0 != Some(d.winner.1))
            .count() as f64
            / n,
        recorded_paths: recorded,
        candidate: fun::summarize(cases, &profiles),
        cases: diffs,
        profiles,
    })
}

fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

/// Markdown for a PR comment or the nightly issue.
pub fn markdown(r: &Report) -> String {
    let c = &r.candidate;
    let mut s = format!(
        "## Regression eval: {} matches\n\nDeterminism: {}. Winner changed in {} of matches. Fun {:.3}, balance penalty {:.3}, objective {:.3}.\n\n| Path | Recorded | Candidate |\n|---|---|---|\n",
        c.matches,
        match (r.same_rules, r.divergences) {
            (0, _) => "no match was played under these rules, so all are counterfactual re-runs".to_string(),
            (n, 0) => format!("all {n} replays under the recorded rules matched"),
            (n, d) => format!("**{d} of {n} replays under the recorded rules diverged**"),
        },
        pct(r.winner_changed),
        c.fun,
        c.penalty,
        c.objective()
    );
    for (p, v) in &c.paths {
        s += &format!(
            "| {p} | {} | {} |\n",
            pct(r.recorded_paths.get(p).copied().unwrap_or(0.0)),
            pct(*v)
        );
    }
    s += "\n| Seat | Win rate | Matches |\n|---|---|---|\n";
    for (k, (w, n)) in &c.seats {
        s += &format!("| {k} | {} | {n} |\n", pct(*w));
    }
    s += "\n| Fun metric | Mean |\n|---|---|\n";
    for (k, v) in &c.mean {
        s += &format!("| {k} | {v:.2} |\n");
    }
    if !c.flags.is_empty() {
        s += "\nFlags:\n";
        for f in &c.flags {
            s += &format!("- {f}\n");
        }
    }
    s
}
