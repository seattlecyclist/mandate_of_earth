//! When agents are consulted (spec §4): scheduled moments before seasons 1, 10,
//! 20 and 30, up to two extra for a big shock or being overtaken, and one for a
//! war declaration or peace offer, within a cap of eight per seat. A rival
//! coming within reach of a victory path also opens one (a threat).

use crate::fixed::Fx;
use crate::map::Map;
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
    /// The final sprint: every seat, before season 35.
    Final,
    /// The bloc's capital was taken, or enemy forces next to it newly outnumber
    /// its garrison (see [`State::capital_alerts`]).
    Capital,
}

/// Seasons completed when the scheduled moments open (before seasons 1, 10, 20, 30).
pub const SCHEDULED: [u32; 4] = [0, 9, 19, 29];
/// Seasons completed when the final sprint opens (before season 35).
pub const FINAL: u32 = 34;
/// Most moments a seat gets in a match.
pub const MAX_MOMENTS: u8 = 8;
/// Most shock, overtaken, threat or capital moments a seat gets.
pub const MAX_EXTRA: u8 = 3;
/// Progress toward a path that counts as within reach.
pub fn near() -> Fx {
    Fx::ratio(75, 100)
}

/// Record blocs whose capital was taken this season (`true`) or whose capital
/// newly has more enemy forces next to it than it holds (`false`).
pub fn capitals(map: &Map, s: &mut State) {
    s.capital_alerts.clear();
    for b in 0..s.blocs.len() {
        if !s.blocs[b].alive {
            continue;
        }
        let cap = s.blocs[b].capital as usize;
        let taken = cap != s.blocs[b].capital_seen as usize;
        let at_war = s.blocs[b].at_war;
        let enemy: Fx = map.adj[cap]
            .iter()
            .map(|&j| &s.regions[j as usize])
            .filter(|r| (r.owner as usize) < 8 && at_war & (1 << r.owner) != 0)
            .map(|r| r.forces)
            .sum();
        let threat = enemy > s.regions[cap].forces;
        if taken || (threat && !s.blocs[b].capital_threat) {
            s.capital_alerts.push((b as u8, taken));
        }
        s.blocs[b].capital_seen = cap as u16;
        s.blocs[b].capital_threat = threat;
    }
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
/// (0 = first) now and before the season. Call [`capitals`] and [`threats`] first.
pub fn plan(s: &mut State, shock_share: &[Fx], rank: &[usize], prev_rank: &[usize]) {
    s.due.clear();
    let scheduled = SCHEDULED.contains(&s.season);
    let last = s.season == FINAL;
    for b in 0..s.blocs.len() {
        let bloc = &mut s.blocs[b];
        if !bloc.alive || bloc.moments >= MAX_MOMENTS {
            bloc.owed_moment = false;
            continue;
        }
        let why = if scheduled {
            Some(Due::Scheduled)
        } else if last {
            Some(Due::Final)
        } else if bloc.owed_moment {
            Some(Due::War)
        } else if bloc.extra_moments < MAX_EXTRA
            && s.capital_alerts.iter().any(|(c, _)| *c as usize == b)
        {
            bloc.extra_moments += 1;
            Some(Due::Capital)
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
        let (_, s, t) = with_map();
        (s, t)
    }

    fn with_map() -> (Map, State, Tuning) {
        let map = Map::load(&testmap::grid(8, 6, 3)).unwrap();
        let owners = partition(&map, 5, 4);
        let s = State::new(&map, &owners, 4);
        (map, s, Tuning::default())
    }

    #[test]
    fn every_seat_gets_the_final_sprint() {
        let (mut s, t) = state();
        s.season = FINAL;
        step(&t, &mut s);
        assert_eq!(s.due.len(), 4);
        assert!(s.due.iter().all(|(_, d)| *d == Due::Final));
    }

    #[test]
    fn a_threatened_or_fallen_capital_opens_a_moment_once() {
        let (map, mut s, t) = with_map();
        let cap = s.blocs[0].capital as usize;
        let j = map.adj[cap][0] as usize;
        let enemy = 1u8;
        s.regions[j].owner = enemy;
        s.blocs[0].at_war |= 1 << enemy;
        s.regions[cap].forces = Fx::int(1);
        s.regions[j].forces = Fx::int(5);
        s.season = 4;
        capitals(&map, &mut s);
        step(&t, &mut s);
        assert_eq!(s.capital_alerts, vec![(0, false)]);
        assert!(s.due.contains(&(0, Due::Capital)), "{:?}", s.due);
        s.season = 5;
        capitals(&map, &mut s);
        step(&t, &mut s);
        assert!(
            s.capital_alerts.is_empty(),
            "still threatened, no new alert"
        );
        s.blocs[0].capital = j as u16;
        s.season = 6;
        capitals(&map, &mut s);
        assert_eq!(s.capital_alerts, vec![(0, true)], "taken");
    }

    /// Bloc 0 stands for the Assembly with pacts with blocs 1 and 2, who back it.
    fn concord_ready(s: &mut State) {
        let n = s.blocs.len();
        for o in [1, 2] {
            s.pact_seasons[o] = u16::MAX;
            s.pact_seasons[o * n] = u16::MAX;
            s.pacts.push(crate::diplomacy::Pact {
                id: o as u32,
                kind: crate::diplomacy::PactKind::Truce,
                a: 0,
                b: o as u8,
                until: 99,
                share: Fx::ZERO,
            });
        }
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
        concord_ready(&mut s);
        s.season = t.assembly_season - 1;
        step(&t, &mut s);
        assert!(s.threats.iter().any(|(_, p)| *p == Path::Concord));
        let (mut s, t) = state();
        concord_ready(&mut s);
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
