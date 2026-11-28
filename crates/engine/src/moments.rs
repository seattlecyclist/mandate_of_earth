//! When agents are consulted (spec §4): scheduled moments before seasons 1, 10,
//! 20 and 30, up to two extra for a big shock or being overtaken, and one for a
//! war declaration or peace offer, within a cap of eight per seat.

use crate::fixed::Fx;
use crate::state::State;

/// Why a moment is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Due {
    /// One of the four scheduled moments.
    Scheduled,
    /// A shock cost the bloc more than 5% of its output.
    Shock,
    /// A rival overtook the bloc in the standings.
    Overtaken,
    /// War was declared on or by the bloc, or peace was offered.
    War,
}

/// Seasons completed when the scheduled moments open (before seasons 1, 10, 20, 30).
pub const SCHEDULED: [u32; 4] = [0, 9, 19, 29];
/// Most moments a seat gets in a match.
pub const MAX_MOMENTS: u8 = 8;
/// Most shock or overtaken moments a seat gets.
pub const MAX_EXTRA: u8 = 2;

/// Decide who is consulted before the next season. `shock_share[b]` is this
/// season's shock loss as a share of output; `rank` and `prev_rank` are standings
/// (0 = first) now and before the season.
pub fn plan(s: &mut State, shock_share: &[Fx], rank: &[usize], prev_rank: &[usize]) {
    s.due.clear();
    let scheduled = SCHEDULED.contains(&s.season);
    for b in 0..s.blocs.len() {
        let bloc = &mut s.blocs[b];
        if !bloc.alive || bloc.moments >= MAX_MOMENTS {
            bloc.owed_moment = false;
            continue;
        }
        let why = if scheduled {
            Some(Due::Scheduled)
        } else if bloc.owed_moment {
            Some(Due::War)
        } else if bloc.extra_moments < MAX_EXTRA
            && shock_share.get(b).is_some_and(|x| *x > Fx::ratio(5, 100))
        {
            bloc.extra_moments += 1;
            Some(Due::Shock)
        } else if bloc.extra_moments < MAX_EXTRA && rank.get(b) > prev_rank.get(b) {
            bloc.extra_moments += 1;
            Some(Due::Overtaken)
        } else {
            None
        };
        bloc.owed_moment = false;
        if let Some(w) = why {
            bloc.moments += 1;
            s.due.push((b as u8, w));
        }
    }
}
