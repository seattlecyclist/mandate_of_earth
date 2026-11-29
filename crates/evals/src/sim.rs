//! Play an archived match again on the current build and trace it season by season.

use crate::case::Case;
use crate::Res;
use mandate_cli::seats::Seat;
use mandate_engine::{Map, Match, MomentInput, Outcome, SeasonEvent, Standing, Tuning};
use mandate_types::SeatKind;
use serde::Serialize;
use std::sync::Arc;

/// How strictly to repeat the match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Mode {
    /// Same inputs at the same seasons, checking every season hash. Only
    /// meaningful under the recorded rules; any divergence is a determinism bug.
    Exact,
    /// Counterfactual: same seed, charters and logged inputs at the same
    /// seasons under new rules. Inputs the new rules reject are no-ops.
    Resim,
    /// Like `Resim`, but scripted seats (house personas, baseline, idle)
    /// decide afresh at each moment; player seats still use their logged inputs.
    Replay,
}

/// One season as a spectator would judge it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeasonTrace {
    /// Score of each bloc after the season.
    pub scores: Vec<f64>,
    /// First place.
    pub leader: u8,
    /// Wars declared at the moment before it.
    pub wars: u32,
    /// Regions taken by assault.
    pub conquests: u32,
    /// Regions that changed hands, by assault or treaty.
    pub changed: u32,
    /// Offers made, and offers accepted, at the moment before it.
    pub offers: (u32, u32),
}

/// A full re-run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trace {
    /// Mode used.
    pub mode: Mode,
    /// Every season played.
    pub seasons: Vec<SeasonTrace>,
    /// Early victory, if any.
    pub outcome: Option<Outcome>,
    /// Final standings.
    pub standings: Vec<Standing>,
    /// First season whose hash differs from the log (exact mode only).
    pub diverged_at: Option<u32>,
    /// Mean separate pieces per bloc at the start (1.0 = every bloc is one piece).
    pub start_pieces: f64,
}

impl Trace {
    /// Early victor, else first place.
    pub fn winner(&self) -> u8 {
        self.outcome.map(|o| o.winner).unwrap_or_else(|| {
            self.standings
                .iter()
                .find(|s| s.place == 1)
                .map_or(0, |s| s.bloc)
        })
    }

    /// Victory path name, `Score` when the match ran its course.
    pub fn path(&self) -> String {
        self.outcome
            .map_or("Score".into(), |o| format!("{:?}", o.path))
    }
}

/// Connected pieces of each bloc's territory over land borders, averaged over blocs.
pub fn pieces(map: &Map, m: &Match) -> f64 {
    let owner: Vec<u8> = m.state().regions.iter().map(|r| r.owner).collect();
    let mut seen = vec![false; owner.len()];
    let mut n = 0usize;
    for s in 0..owner.len() {
        if seen[s] {
            continue;
        }
        n += 1;
        let mut stack = vec![s];
        seen[s] = true;
        while let Some(r) = stack.pop() {
            for &x in &map.borders[r] {
                let x = x as usize;
                if !seen[x] && owner[x] == owner[s] {
                    seen[x] = true;
                    stack.push(x);
                }
            }
        }
    }
    n as f64 / m.state().blocs.len() as f64
}

fn scripted(c: &Case, b: usize) -> Option<Seat> {
    let s = c.seats.get(b)?;
    if s.kind == SeatKind::PlayerMcp {
        return None;
    }
    Seat::parse(s.persona.as_deref()?).ok()
}

/// Re-run `c` on `map` under `tuning`.
pub fn run(c: &Case, map: Arc<Map>, tuning: Arc<Tuning>, mode: Mode) -> Res<Trace> {
    let log = &c.engine;
    let blocs = log.blocs as usize;
    let mut m = Match::new(map.clone(), tuning, log.seed, blocs).map_err(|e| e.to_string())?;
    let start_pieces = pieces(&map, &m);
    let seats: Vec<Option<Seat>> = (0..blocs)
        .map(|b| (mode == Mode::Replay).then(|| scripted(c, b)).flatten())
        .collect();
    let mut next = 0;
    let mut t = Trace {
        mode,
        seasons: vec![],
        outcome: None,
        standings: vec![],
        diverged_at: None,
        start_pieces,
    };
    while !m.is_over() {
        let season = m.state().season;
        let owners: Vec<u8> = m.state().regions.iter().map(|r| r.owner).collect();
        let due: Vec<usize> = m.moments_due().iter().map(|(b, _)| *b as usize).collect();
        let mut now = vec![];
        while let Some(li) = log.inputs.get(next).filter(|li| li.season <= season) {
            next += 1;
            let charter = matches!(li.input, MomentInput::Charter { .. });
            if li.season == season && (seats[li.bloc as usize].is_none() || charter) {
                now.push(li.clone());
            }
        }
        // Same order as the server: proposals in seat order, then answers in seat order.
        let answer = |i: &MomentInput| matches!(i, MomentInput::Answer { .. });
        let apply = |m: &mut Match, b: usize, answers: bool| -> Res<()> {
            for li in now
                .iter()
                .filter(|li| li.bloc as usize == b && answer(&li.input) == answers)
            {
                m.apply(b, li.input.clone()).map_err(|e| e.to_string())?;
            }
            Ok(())
        };
        if seats.iter().all(Option::is_none) {
            for li in &now {
                m.apply(li.bloc as usize, li.input.clone())
                    .map_err(|e| e.to_string())?;
            }
        } else {
            for (b, seat) in seats.iter().enumerate() {
                match *seat {
                    Some(s) if due.contains(&b) => s.propose(&mut m, b)?,
                    Some(_) => {}
                    None => apply(&mut m, b, false)?,
                }
            }
            for (b, seat) in seats.iter().enumerate() {
                match *seat {
                    Some(s) => s.respond(&mut m, b)?,
                    None => apply(&mut m, b, true)?,
                }
            }
        }
        let now = m
            .log()
            .inputs
            .iter()
            .rev()
            .take_while(|i| i.season == season);
        let tally =
            |f: fn(&MomentInput) -> bool| now.clone().filter(|i| f(&i.input)).count() as u32;
        let wars = tally(|i| matches!(i, MomentInput::DeclareWar { .. }));
        let offers = (
            tally(|i| matches!(i, MomentInput::Offer { .. })),
            tally(|i| matches!(i, MomentInput::Answer { accept: true, .. })),
        );
        let ev = m.step().map_err(|e| e.to_string())?;
        let st = m.standings();
        let mut scores = vec![0.0; blocs];
        for s in &st {
            scores[s.bloc as usize] = s.score.to_f64();
        }
        let count = |f: &dyn Fn(&SeasonEvent) -> bool| ev.iter().filter(|e| f(e)).count() as u32;
        t.seasons.push(SeasonTrace {
            scores,
            leader: st.iter().find(|s| s.place == 1).map_or(0, |s| s.bloc),
            wars,
            conquests: count(&|e| matches!(e, SeasonEvent::Assault { won: true, .. })),
            changed: m
                .state()
                .regions
                .iter()
                .zip(&owners)
                .filter(|(r, o)| r.owner != **o)
                .count() as u32,
            offers,
        });
        let k = m.state().season as usize;
        if mode == Mode::Exact
            && t.diverged_at.is_none()
            && log.hashes.get(k - 1) != Some(&m.state().hash())
        {
            t.diverged_at = Some(k as u32);
        }
    }
    if mode == Mode::Exact && t.diverged_at.is_none() && log.hashes.len() != t.seasons.len() {
        t.diverged_at = Some(t.seasons.len().min(log.hashes.len()) as u32 + 1);
    }
    t.outcome = m.outcome();
    t.standings = m.standings();
    Ok(t)
}
