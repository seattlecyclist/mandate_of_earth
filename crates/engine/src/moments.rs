//! When agents are consulted (spec §4): scheduled moments before seasons 1, 10,
//! 20 and 30, up to two extra for a big shock or being overtaken, and one for a
//! war declaration or peace offer, within a cap of eight per seat. A rival
//! coming within reach of a victory path also opens one (a threat).

use crate::fixed::Fx;
use crate::state::State;
use crate::tuning::Tuning;
use crate::victory::{self, Path};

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
    /// A rival came within reach of a victory path (see [`State::threats`]).
    Threat,
}

/// Seasons completed when the scheduled moments open (before seasons 1, 10, 20, 30).
pub const SCHEDULED: [u32; 4] = [0, 9, 19, 29];
/// Most moments a seat gets in a match.
pub const MAX_MOMENTS: u8 = 8;
/// Most shock, overtaken or threat moments a seat gets.
pub const MAX_EXTRA: u8 = 2;
/// Progress toward a path that counts as within reach.
pub fn near() -> Fx {
    Fx::ratio(85, 100)
}
/// Concord threats count from this many seasons before the Assembly vote.
pub const CONCORD_LEAD: u32 = 5;

/// Record rivals that came within reach of a victory path this season, once per
/// bloc and path. Within reach: progress of at least 85% ([`victory::progress`]),
/// or Frontier stage 4, or a prosperity streak one season short. A gated path
/// counts only once it can end the match next season (Concord from five seasons
/// before the vote until the vote).
pub fn threats(t: &Tuning, s: &mut State) {
    s.threats.clear();
    let open = |p: Path, season: u32| match p {
        Path::Dominion => season + 1 >= t.dominion_from,
        Path::Renown => season + 1 >= t.renown_from,
        Path::Prosperity => season + 1 >= t.prosperity_from,
        Path::Concord => season < t.assembly_season && season + CONCORD_LEAD >= t.assembly_season,
        _ => true,
    };
    const PATHS: [Path; 5] = [
        Path::Dominion,
        Path::Ascendancy,
        Path::Renown,
        Path::Prosperity,
        Path::Concord,
    ];
    for b in 0..s.blocs.len() {
        if !s.blocs[b].alive {
            continue;
        }
        let prog = victory::progress(t, s, b);
        let (stages, streak) = (s.blocs[b].stages, s.blocs[b].prosperity_streak);
        for (i, &p) in PATHS.iter().enumerate() {
            let close = prog[i] >= near()
                || (p == Path::Ascendancy && stages >= 4)
                || (p == Path::Prosperity && streak > 0 && streak + 1 >= t.prosperity_seasons);
            if close && open(p, s.season) && s.blocs[b].warned & (1 << p as u8) == 0 {
                s.blocs[b].warned |= 1 << p as u8;
                s.threats.push((b as u8, p));
            }
        }
    }
}

/// Decide who is consulted before the next season. `shock_share[b]` is this
/// season's shock loss as a share of output; `rank` and `prev_rank` are standings
/// (0 = first) now and before the season. Call [`threats`] first.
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
        } else if bloc.extra_moments < MAX_EXTRA && s.threats.iter().any(|(r, _)| *r as usize != b)
        {
            bloc.extra_moments += 1;
            Some(Due::Threat)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocs::partition;
    use crate::map::Map;
    use crate::testmap;

    fn state() -> (State, Tuning) {
        let map = Map::load(&testmap::grid(8, 6, 3)).unwrap();
        let owners = partition(&map, 5, 4);
        (State::new(&map, &owners, 4), Tuning::default())
    }

    fn step(t: &Tuning, s: &mut State) {
        threats(t, s);
        plan(s, &[], &[], &[]);
    }

    #[test]
    fn a_rival_near_a_win_opens_a_moment_for_the_others_once() {
        let (mut s, t) = state();
        s.season = 4;
        s.blocs[2].stages = 4;
        step(&t, &mut s);
        assert_eq!(s.threats, vec![(2, Path::Ascendancy)]);
        assert_eq!(
            s.due,
            vec![(0, Due::Threat), (1, Due::Threat), (3, Due::Threat)]
        );
        assert_eq!(s.blocs[0].extra_moments, 1);
        assert_eq!(s.blocs[2].extra_moments, 0);
        s.season = 5;
        step(&t, &mut s);
        assert!(
            s.threats.is_empty() && s.due.is_empty(),
            "once per rival and path"
        );
    }

    #[test]
    fn gated_paths_warn_only_when_they_can_end_the_match() {
        let (mut s, t) = state();
        s.blocs[1].prosperity_streak = t.prosperity_seasons - 1;
        s.season = t.prosperity_from - 2;
        step(&t, &mut s);
        assert!(s.threats.is_empty(), "Prosperity is not open yet");
        s.season = t.prosperity_from - 1;
        step(&t, &mut s);
        assert_eq!(s.threats, vec![(1, Path::Prosperity)]);
        let (mut s, t) = state();
        s.pact_seasons.iter_mut().for_each(|p| *p = u16::MAX);
        s.season = t.assembly_season - 1;
        step(&t, &mut s);
        assert!(s.threats.iter().any(|(_, p)| *p == Path::Concord));
        let (mut s, t) = state();
        s.pact_seasons.iter_mut().for_each(|p| *p = u16::MAX);
        s.season = t.assembly_season;
        step(&t, &mut s);
        assert!(
            !s.threats.iter().any(|(_, p)| *p == Path::Concord),
            "the vote has passed"
        );
    }

    #[test]
    fn threats_count_against_the_extra_cap_and_beat_overtaken() {
        let (mut s, t) = state();
        s.season = 4;
        s.blocs[0].extra_moments = MAX_EXTRA - 1;
        s.blocs[2].stages = 4;
        threats(&t, &mut s);
        plan(&mut s, &[], &[1, 0, 2, 3], &[0, 1, 2, 3]);
        assert!(s.due.contains(&(0, Due::Threat)), "{:?}", s.due);
        assert_eq!(s.blocs[0].extra_moments, MAX_EXTRA);
        s.blocs[3].stages = 4;
        s.season = 5;
        step(&t, &mut s);
        assert!(!s.due.iter().any(|(b, _)| *b == 0), "cap reached");
        assert!(s.due.contains(&(1, Due::Threat)));
    }
}
