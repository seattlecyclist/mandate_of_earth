//! Hill-climb the rules toward a more fun, balanced game, with the simulator only.
//!
//! Each candidate tuning plays the same seeds (common random numbers, so two
//! candidates differ by the rules, not by luck) with scripted seats, or
//! re-plays an archived corpus, and is scored by [`Summary::objective`]. A
//! coordinate search steps one constant at a time, keeps a step only if it
//! beats the noise margin, and halves the step when nothing helps. The best
//! tuning is then checked on held-out seeds. Output is a ranked list of
//! proposals for the engine thread; nothing here changes the rules.

use crate::case::Case;
use crate::fun::{self, MatchFun, Summary};
use crate::sim::Mode;
use crate::{knobs, synth, Res};
use mandate_engine::{Map, Tuning};
use serde::Serialize;
use std::sync::Arc;

/// Constants searched by default: one or two per victory path plus war costs.
pub const KNOBS: [&str; 10] = [
    "stage_cost",
    "research_rate",
    "renown_ratio",
    "prosperity_gain",
    "prosperity_seasons",
    "dominion_share",
    "assault_margin",
    "raise_cost",
    "upkeep",
    "combat_losses",
];

/// What to search.
pub struct Opts {
    /// Maps matches rotate through.
    pub maps: Vec<Arc<Map>>,
    /// Archived corpus to re-play instead of fresh scripted matches.
    pub corpus: Option<Vec<Case>>,
    /// Matches per evaluation.
    pub matches: u64,
    /// Blocs per match.
    pub blocs: usize,
    /// First training seed; validation seeds follow the training ones.
    pub seed0: u64,
    /// Constants to search.
    pub knobs: Vec<String>,
    /// Coordinate rounds.
    pub rounds: usize,
    /// Starting relative step (0.15 = ±15%).
    pub step: f64,
}

/// A scored tuning.
#[derive(Debug, Clone, Serialize)]
pub struct Scored {
    /// Changed constants as plain decimals, from the starting tuning.
    pub changes: Vec<(String, f64, f64)>,
    /// Training objective.
    pub objective: f64,
    /// Summary on the training seeds.
    pub summary: Summary,
}

/// The search result.
#[derive(Debug, Clone, Serialize)]
pub struct Result {
    /// The starting tuning's score.
    pub base: Scored,
    /// Best single-constant change for each knob, best first.
    pub singles: Vec<Scored>,
    /// Best combination found.
    pub best: Scored,
    /// Objective of base and best on held-out seeds.
    pub validation: (f64, f64),
    /// Tunings evaluated.
    pub evaluations: usize,
}

/// Play and profile one tuning on seeds `seed0..seed0+n`, using every core.
pub fn evaluate(o: &Opts, tuning: &Arc<Tuning>, seed0: u64) -> Res<Summary> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let jobs: Vec<u64> = (0..o.matches).collect();
    let out: Vec<Res<Vec<(Case, MatchFun)>>> = std::thread::scope(|s| {
        let hs: Vec<_> = jobs
            .chunks(jobs.len().div_ceil(threads).max(1))
            .map(|chunk| {
                s.spawn(move || {
                    chunk
                        .iter()
                        .map(|&i| {
                            let (c, mode) = match &o.corpus {
                                Some(cs) => (cs[i as usize % cs.len()].clone(), Mode::Replay),
                                None => {
                                    let map = &o.maps[i as usize % o.maps.len()];
                                    (synth::case(map, tuning, seed0 + i, o.blocs)?, Mode::Resim)
                                }
                            };
                            let map = o
                                .maps
                                .iter()
                                .find(|m| m.id == c.engine.map_id)
                                .ok_or("map not loaded")?;
                            let f = fun::measure(&c, map.clone(), tuning.clone(), mode)?.1;
                            Ok((c, f))
                        })
                        .collect()
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("worker panicked".into())))
            .collect()
    });
    let (cases, profiles): (Vec<Case>, Vec<MatchFun>) = out
        .into_iter()
        .collect::<Res<Vec<_>>>()?
        .into_iter()
        .flatten()
        .unzip();
    Ok(fun::summarize(&cases, &profiles))
}

fn diff(base: &Tuning, t: &Tuning, ks: &[String]) -> Res<Vec<(String, f64, f64)>> {
    let mut v = vec![];
    for k in ks {
        let (a, b) = (knobs::get(base, k)?, knobs::get(t, k)?);
        if (a - b).abs() > 1e-9 {
            v.push((k.clone(), a, b));
        }
    }
    Ok(v)
}

/// Noise margin: an improvement must beat this to count.
pub const MARGIN: f64 = 0.005;

/// Run the search from `start`.
pub fn climb(o: &Opts, start: &Arc<Tuning>) -> Res<Result> {
    let mut evals = 0;
    let mut score = |t: &Arc<Tuning>| -> Res<Scored> {
        evals += 1;
        let s = evaluate(o, t, o.seed0)?;
        Ok(Scored {
            changes: diff(start, t, &o.knobs)?,
            objective: s.objective(),
            summary: s,
        })
    };
    let base = score(start)?;
    let mut singles: Vec<Scored> = vec![];
    let (mut cur, mut cur_s) = (start.clone(), base.clone());
    let mut step = o.step;
    for round in 0..o.rounds {
        let mut best: Option<(Arc<Tuning>, Scored)> = None;
        for k in &o.knobs {
            let x = knobs::get(&cur, k)?;
            for dir in [-1.0, 1.0] {
                let y = if k.ends_with("seasons") {
                    (x + dir).max(1.0)
                } else {
                    x * (1.0 + dir * step)
                };
                let t = Arc::new(knobs::set(&cur, k, y)?);
                let s = score(&t)?;
                if round == 0 {
                    singles.push(s.clone());
                }
                if s.objective
                    > best
                        .as_ref()
                        .map_or(cur_s.objective + MARGIN, |b| b.1.objective)
                {
                    best = Some((t, s));
                }
            }
        }
        match best {
            Some((t, s)) => (cur, cur_s) = (t, s),
            None => step /= 2.0,
        }
    }
    singles.sort_by(|a, b| b.objective.total_cmp(&a.objective));
    let mut seen = std::collections::BTreeSet::new();
    singles.retain(|s| s.changes.first().is_some_and(|c| seen.insert(c.0.clone())));
    let held = o.seed0 + o.matches;
    let validation = (
        evaluate(o, start, held)?.objective(),
        evaluate(o, &cur, held)?.objective(),
    );
    Ok(Result {
        base,
        singles,
        best: cur_s,
        validation,
        evaluations: evals + 2,
    })
}

/// Markdown proposals for the engine thread.
pub fn markdown(r: &Result) -> String {
    let m = |s: &Summary, k: &str| s.mean.get(k).copied().unwrap_or(0.0);
    let row = |label: String, s: &Scored| {
        format!(
            "| {label} | {:.3} | {:.3} | {:.3} | {:.0}% | {:.1} | {:.0}% | {:.0}% |\n",
            s.objective,
            s.summary.fun,
            s.summary.penalty,
            m(&s.summary, "war_share") * 100.0,
            m(&s.summary, "lead_changes"),
            m(&s.summary, "comeback") * 100.0,
            m(&s.summary, "agency") * 100.0
        )
    };
    let ch = |s: &Scored| {
        s.changes
            .iter()
            .map(|(k, a, b)| format!("`{k}` {a:.3} → {b:.3}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut out = format!(
        "## Rules proposals from the fun hill-climb\n\n{} tunings evaluated. Held-out seeds: base {:.3}, best {:.3}.\n\n| Tuning | Objective | Fun | Penalty | Wars | Lead changes | Comebacks | Agency |\n|---|---|---|---|---|---|---|---|\n",
        r.evaluations, r.validation.0, r.validation.1
    );
    out += &row("current rules".into(), &r.base);
    out += &row(format!("best: {}", ch(&r.best)), &r.best);
    for s in r.singles.iter().take(5) {
        out += &row(ch(s), s);
    }
    out += &format!(
        "\nFlags under the current rules: {}\n",
        r.base.summary.flags.join("; ")
    );
    out
}
