//! Fun metrics: what makes a match worth watching and worth playing again,
//! measured per match from a [`Trace`] and summed up over a corpus.
//!
//! Each metric is a proxy with a reason (see `evals/FUN.md`): tension
//! (close finish, lead changes), arc (comebacks, late drama), conflict (wars,
//! regions changing hands), agency (decisions beat the starting map), variety
//! (many ways to win) and pace (matches neither end early nor drag).

use crate::case::Case;
use crate::sim::{self, Mode, Trace};
use crate::Res;
use mandate_engine::{Map, MomentInput, Tuning};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

/// One match's fun profile.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchFun {
    /// Match id.
    pub id: String,
    /// Victory path or `Score`.
    pub path: String,
    /// Winning bloc and the seat key that held it (`player` for player seats).
    pub winner: (u8, String),
    /// Seasons played.
    pub seasons: u32,
    /// Times first place changed hands.
    pub lead_changes: u32,
    /// 1 minus the final gap between first and second, as a share of first's score.
    pub closeness: f64,
    /// The winner was not leading at the halfway season.
    pub comeback: bool,
    /// First place changed in the last quarter of the match.
    pub late_drama: bool,
    /// Wars declared.
    pub wars: u32,
    /// Regions taken by assault or ceded by treaty.
    pub regions_changed: u32,
    /// Offers accepted with terms applied.
    pub deals: u32,
    /// Mean pieces per bloc at the start (1 = contiguous).
    pub start_pieces: f64,
    /// The winner differs from the winner of the same seed with nobody deciding anything.
    pub agency: bool,
    /// Share of sampled moments whose removal changes the winner.
    pub decisive: f64,
}

/// Seat key for a bloc: persona, or `player` for player seats.
pub fn seat_key(c: &Case, b: u8) -> String {
    c.seats
        .get(b as usize)
        .and_then(|s| s.persona.clone())
        .unwrap_or_else(|| "player".into())
}

/// Most moments removed one at a time per match when measuring decisiveness.
pub const MOMENT_SAMPLES: usize = 6;

/// Profile one case under `tuning` in `mode`.
pub fn measure(c: &Case, map: Arc<Map>, tuning: Arc<Tuning>, mode: Mode) -> Res<(Trace, MatchFun)> {
    let t = sim::run(c, map.clone(), tuning.clone(), mode)?;
    let n = t.seasons.len();
    let leaders: Vec<u8> = t.seasons.iter().map(|s| s.leader).collect();
    let changes: Vec<usize> = (1..n).filter(|&i| leaders[i] != leaders[i - 1]).collect();
    let winner = t.winner();
    let mut fin: Vec<f64> = t.standings.iter().map(|s| s.score.to_f64()).collect();
    fin.sort_by(|a, b| b.total_cmp(a));
    let closeness = match fin.as_slice() {
        [a, b, ..] if *a > 0.0 => 1.0 - ((a - b) / a).clamp(0.0, 1.0),
        _ => 0.0,
    };
    // Agency: the same seed with every logged decision removed.
    let mut idle = c.clone();
    idle.engine.inputs.clear();
    let base = sim::run(&idle, map.clone(), tuning.clone(), Mode::Resim)?;
    // Decisiveness: drop one moment (a seat's inputs in one season) at a time.
    let mut moments: Vec<(u32, u8)> = c
        .engine
        .inputs
        .iter()
        .filter(|i| !matches!(i.input, MomentInput::Charter { .. }))
        .map(|i| (i.season, i.bloc))
        .collect();
    moments.dedup();
    let step = moments.len().div_ceil(MOMENT_SAMPLES).max(1);
    let sample: Vec<_> = moments.iter().step_by(step).collect();
    let mut flips = 0;
    for &&(season, bloc) in &sample {
        let mut cut = c.clone();
        cut.engine
            .inputs
            .retain(|i| (i.season, i.bloc) != (season, bloc));
        flips += usize::from(
            sim::run(&cut, map.clone(), tuning.clone(), Mode::Resim)?.winner() != winner,
        );
    }
    let sum = |f: fn(&sim::SeasonTrace) -> u32| t.seasons.iter().map(f).sum::<u32>();
    let f = MatchFun {
        id: c.match_id.clone(),
        path: t.path(),
        winner: (winner, seat_key(c, winner)),
        seasons: n as u32,
        lead_changes: changes.len() as u32,
        closeness,
        comeback: n > 1 && leaders[n / 2] != winner,
        late_drama: changes.iter().any(|&i| i >= n * 3 / 4),
        wars: sum(|s| s.wars),
        regions_changed: sum(|s| s.changed),
        deals: sum(|s| s.offers.1),
        start_pieces: t.start_pieces,
        agency: base.winner() != winner,
        decisive: if sample.is_empty() {
            0.0
        } else {
            flips as f64 / sample.len() as f64
        },
    };
    Ok((t, f))
}

/// A corpus's fun and balance, with the composite objective the hill-climb maximises.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    /// Matches.
    pub matches: usize,
    /// Share of matches ending on each path.
    pub paths: BTreeMap<String, f64>,
    /// Win rate of each seat key, and its matches played.
    pub seats: BTreeMap<String, (f64, usize)>,
    /// Mean per-match metrics.
    pub mean: BTreeMap<&'static str, f64>,
    /// Composite fun, 0 to 1.
    pub fun: f64,
    /// Balance penalty, 0 when every path and seat is in range.
    pub penalty: f64,
    /// Known problems the numbers show.
    pub flags: Vec<String>,
}

impl Summary {
    /// What the hill-climb maximises.
    pub fn objective(&self) -> f64 {
        self.fun - self.penalty
    }
}

/// Victory paths counted for variety.
pub const PATHS: [&str; 6] = [
    "Dominion",
    "Ascendancy",
    "Renown",
    "Prosperity",
    "Concord",
    "Score",
];

/// Players who come back, from pulled corpora's private player keys, with
/// cases oldest first: `return_rate` is the share of players seen in two or
/// more matches, `rematch_after_loss` the share of losses followed by another
/// match by the same player.
fn returns(cases: &[Case], fun: &[MatchFun], m: &mut BTreeMap<&'static str, f64>) {
    let mut seen: BTreeMap<&str, Vec<bool>> = BTreeMap::new();
    for (c, f) in cases.iter().zip(fun) {
        for (b, s) in c.seats.iter().enumerate() {
            if let Some(k) = &s.player_key {
                seen.entry(k).or_default().push(f.winner.0 as usize == b);
            }
        }
    }
    if seen.is_empty() {
        return;
    }
    let back = seen.values().filter(|v| v.len() > 1).count();
    m.insert("return_rate", back as f64 / seen.len() as f64);
    let (mut losses, mut again) = (0, 0);
    for v in seen.values() {
        for (i, won) in v.iter().enumerate() {
            if !won {
                losses += 1;
                again += usize::from(i + 1 < v.len());
            }
        }
    }
    if losses > 0 {
        m.insert("rematch_after_loss", again as f64 / losses as f64);
    }
}

/// Sum up profiles. `cases` gives the seats each profile's match had.
pub fn summarize(cases: &[Case], fun: &[MatchFun]) -> Summary {
    let n = fun.len().max(1) as f64;
    let share = |p: &dyn Fn(&MatchFun) -> bool| fun.iter().filter(|f| p(f)).count() as f64 / n;
    let mean = |p: &dyn Fn(&MatchFun) -> f64| fun.iter().map(p).sum::<f64>() / n;
    let paths: BTreeMap<String, f64> = PATHS
        .iter()
        .map(|p| (p.to_string(), share(&|f| f.path == *p)))
        .collect();
    let mut seats: BTreeMap<String, (f64, usize)> = BTreeMap::new();
    for (c, f) in cases.iter().zip(fun) {
        for b in 0..c.seats.len() as u8 {
            let e = seats.entry(seat_key(c, b)).or_default();
            e.1 += 1;
            e.0 += f64::from(u8::from(f.winner.0 == b));
        }
    }
    for v in seats.values_mut() {
        v.0 /= v.1.max(1) as f64;
    }
    let entropy = -paths
        .values()
        .filter(|&&p| p > 0.0)
        .map(|p| p * p.ln())
        .sum::<f64>()
        / (PATHS.len() as f64).ln();
    let mut m: BTreeMap<&'static str, f64> = [
        ("seasons", mean(&|f| f.seasons as f64)),
        ("lead_changes", mean(&|f| f.lead_changes as f64)),
        ("closeness", mean(&|f| f.closeness)),
        ("comeback", share(&|f| f.comeback)),
        ("late_drama", share(&|f| f.late_drama)),
        ("war_share", share(&|f| f.wars > 0)),
        ("regions_changed_share", share(&|f| f.regions_changed > 0)),
        ("deals", mean(&|f| f.deals as f64)),
        ("start_pieces", mean(&|f| f.start_pieces)),
        ("agency", share(&|f| f.agency)),
        ("decisive", mean(&|f| f.decisive)),
        ("path_variety", entropy),
    ]
    .into();
    // Real matches only: how moments were decided and what players reported.
    let moments: Vec<_> = cases.iter().flat_map(|c| &c.moments).collect();
    if !moments.is_empty() {
        let missed = moments
            .iter()
            .filter(|x| matches!(x.source.as_str(), "deadline" | "failed"))
            .count();
        m.insert("missed_moments", missed as f64 / moments.len() as f64);
        let cost: u64 = moments.iter().map(|x| x.cost_micros).sum();
        m.insert("house_usd_per_match", cost as f64 / 1e6 / n);
        let fb: u32 = cases.iter().flat_map(|c| c.feedback.values()).sum();
        m.insert("feedback_per_match", f64::from(fb) / n);
    }
    returns(cases, fun, &mut m);
    let pace = mean(&|f| (f.seasons as f64 / 20.0).min(1.0));
    let fun_score = 0.20 * m["closeness"]
        + 0.10 * (m["lead_changes"] / 3.0).min(1.0)
        + 0.10 * m["comeback"]
        + 0.15 * m["regions_changed_share"]
        + 0.15 * entropy
        + 0.10 * m["agency"]
        + 0.10 * m["decisive"].min(0.5) * 2.0
        + 0.10 * pace;
    let fair = 1.0 / cases.first().map_or(4, |c| c.seats.len()) as f64;
    let mut penalty = 0.0;
    let mut flags = vec![];
    for (p, &s) in &paths {
        let off = (0.04 - s).max(s - 0.35).max(0.0);
        penalty += off;
        if off > 0.0 {
            flags.push(format!(
                "{p} ends {:.0}% of matches (want 4 to 35%)",
                s * 100.0
            ));
        }
    }
    for (k, &(w, played)) in &seats {
        let off = (w - fair).abs() - 0.10;
        if played >= 10 && off > 0.0 {
            penalty += off;
            flags.push(format!(
                "{k} wins {:.0}% of {played} (fair {:.0}%)",
                w * 100.0,
                fair * 100.0
            ));
        }
    }
    if m["war_share"] < 0.25 {
        flags.push(format!(
            "only {:.0}% of matches have a war",
            m["war_share"] * 100.0
        ));
    }
    if m["start_pieces"] > 1.5 {
        flags.push(format!(
            "blocs start in {:.1} pieces on average (patchwork)",
            m["start_pieces"]
        ));
    }
    Summary {
        matches: fun.len(),
        paths,
        seats,
        mean: m,
        fun: fun_score,
        penalty,
        flags,
    }
}
