//! Scripted seats: who plays each bloc at its moments, with no model calls.

use crate::Res;
use mandate_engine::{Match, MomentInput, Policy};

/// A scripted seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    /// Keeps the engine's default balanced policy for the whole match.
    Baseline,
    /// Does nothing every season; the engine's own do-nothing yardstick.
    Idle,
}

impl Seat {
    /// Parse a seat name.
    pub fn parse(s: &str) -> Res<Seat> {
        match s {
            "baseline" => Ok(Seat::Baseline),
            "idle" => Ok(Seat::Idle),
            _ => Err(format!("unknown seat {s:?} (baseline, idle)")),
        }
    }

    /// Parse a comma-separated list, one seat per bloc.
    pub fn parse_list(s: &str) -> Res<Vec<Seat>> {
        s.split(',').map(|p| Seat::parse(p.trim())).collect()
    }

    /// Play this seat's moment for `bloc`.
    pub fn moment(self, m: &mut Match, bloc: usize) -> Res<()> {
        if self == Seat::Idle {
            let policy = Policy::idle();
            m.apply(bloc, MomentInput::Policy { policy })
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Play a whole match: each due moment is played by its seat, then the next season runs.
pub fn play(m: &mut Match, seats: &[Seat]) -> Res<()> {
    loop {
        let due: Vec<u8> = m.moments_due().iter().map(|(b, _)| *b).collect();
        for b in due {
            seats[b as usize].moment(m, b as usize)?;
        }
        if m.step().is_err() {
            return Ok(());
        }
    }
}
