//! Scripted seats: who plays each bloc at its moments, with no model calls.

use crate::persona;
use crate::Res;
use mandate_agents::persona::Persona;
use mandate_engine::{Match, MomentInput, Policy, SeasonEvent};

/// A scripted seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    /// Keeps the engine's default balanced policy for the whole match.
    Baseline,
    /// Does nothing every season; the engine's own do-nothing yardstick.
    Idle,
    /// Eval-only aggressive agent that mimics a human player rushing a neighbour.
    Rusher,
    /// One of the five scripted house personas.
    House(Persona),
}

impl Seat {
    /// Parse a seat name.
    pub fn parse(s: &str) -> Res<Seat> {
        match s {
            "baseline" => Ok(Seat::Baseline),
            "idle" => Ok(Seat::Idle),
            "rusher" => Ok(Seat::Rusher),
            _ => Persona::from_key(s).map(Seat::House).ok_or_else(|| {
                format!("unknown seat {s:?} (baseline, idle, industrialist, steward, connector, opportunist, scholar)")
            }),
        }
    }

    /// The name this seat is parsed from.
    pub fn name(self) -> String {
        match self {
            Seat::Baseline => "baseline".into(),
            Seat::Idle => "idle".into(),
            Seat::Rusher => "rusher".into(),
            Seat::House(p) => p.key().into(),
        }
    }

    /// Parse a comma-separated list, one seat per bloc.
    pub fn parse_list(s: &str) -> Res<Vec<Seat>> {
        s.split(',').map(|p| Seat::parse(p.trim())).collect()
    }

    /// Propose phase of this seat's moment for `bloc`.
    pub fn propose(self, m: &mut Match, bloc: usize) -> Res<()> {
        match self {
            Seat::Baseline => Ok(()),
            Seat::Idle => m
                .apply(
                    bloc,
                    MomentInput::Policy {
                        policy: Policy::idle(),
                    },
                )
                .map(|_| ())
                .map_err(|e| e.to_string()),
            Seat::Rusher => persona::propose_with(m, bloc, mandate_agents::scripted::rusher),
            Seat::House(p) => persona::propose(p, m, bloc),
        }
    }

    /// Respond phase: answer offers waiting for `bloc`. Baseline and idle seats decline by ignoring them.
    pub fn respond(self, m: &mut Match, bloc: usize) -> Res<()> {
        match self {
            Seat::House(p) => persona::respond(p, m, bloc),
            _ => Ok(()),
        }
    }
}

/// Play a whole match: each due moment is played by its seat, then the next season runs.
pub fn play(m: &mut Match, seats: &[Seat]) -> Res<()> {
    play_with(m, seats, |_, _| {})
}

/// Like [`play`], calling `after` once after every season with that season's events.
pub fn play_with(
    m: &mut Match,
    seats: &[Seat],
    mut after: impl FnMut(&Match, &[SeasonEvent]),
) -> Res<()> {
    loop {
        let due: Vec<u8> = m.moments_due().iter().map(|(b, _)| *b).collect();
        for &b in &due {
            seats[b as usize].propose(m, b as usize)?;
        }
        for (b, seat) in seats.iter().enumerate() {
            seat.respond(m, b)?;
        }
        match m.step() {
            Ok(ev) => after(m, &ev),
            Err(_) => return Ok(()),
        }
    }
}
