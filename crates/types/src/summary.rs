//! The end-of-match summary: a short, shareable breakdown that agents tell
//! their player and the replay page draws as a timeline card. Built only from
//! public data ([`MatchState`] and the per-season owners), so the MCP gateway
//! and the public API serve the same thing.

use crate::{MatchState, SeasonOwners, SeatId, TerritoryId};
use std::collections::BTreeMap;

/// A seat gaining or losing at least this many regions in one season is a turning point.
pub const SWING_AT: i64 = 3;
/// At most this many turning points, keeping the biggest.
pub const MAX_TURNING_POINTS: usize = 8;

/// The summary of an ended match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchSummary {
    /// What decided the match, in season order.
    pub turning_points: Vec<TurningPoint>,
    /// Final score per seat, in placing order.
    pub score: Vec<ScoreLine>,
    /// Whether each seat kept its pledges. Empty until the match server reports them.
    pub pledges: Vec<PledgeLine>,
    /// Regions held at the end minus at the start, per seat.
    pub swings: Vec<Swing>,
}

/// One moment that decided the match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TurningPoint {
    /// Season, counting from 1.
    pub season: u32,
    /// `capital_fell`, `region_swing`, `lead_change` or `victory`.
    pub kind: String,
    /// One plain sentence.
    pub text: String,
    /// The seat it is about (the gainer, the new leader or the winner).
    pub colour: SeatId,
}

/// A seat's final score.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScoreLine {
    /// The seat.
    pub colour: SeatId,
    /// Final placing, from 1.
    pub place: u8,
    /// Final score.
    pub total: i64,
    /// What stands behind it.
    pub parts: ScoreParts,
}

/// Public parts of a final score.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScoreParts {
    /// Regions held.
    pub regions: u32,
    /// Share of the country's regions, whole percent.
    pub land_pct: u8,
    /// Renown.
    pub renown: i64,
    /// Frontier stages completed.
    pub stages: u8,
}

/// One pledge and whether it held.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PledgeLine {
    /// The seat.
    pub colour: SeatId,
    /// The pledge, such as `keep_every_pact`.
    pub pledge: String,
    /// Kept to the end.
    pub kept: bool,
}

/// A seat's change in land over the match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Swing {
    /// The seat.
    pub colour: SeatId,
    /// Regions at the end minus regions at the start.
    pub regions_delta: i64,
}

fn counts(o: &BTreeMap<TerritoryId, SeatId>) -> BTreeMap<SeatId, i64> {
    let mut c = BTreeMap::new();
    for s in o.values() {
        *c.entry(s.clone()).or_insert(0) += 1;
    }
    c
}

fn leader(c: &BTreeMap<SeatId, i64>) -> Option<SeatId> {
    let top = c.values().copied().max()?;
    let mut at_top = c.iter().filter(|(_, n)| **n == top);
    let first = at_top.next()?.0.clone();
    at_top.next().is_none().then_some(first)
}

/// The summary of `state` (an ended match) from its per-season owners.
pub fn match_summary(state: &MatchState, seasons: &[SeasonOwners]) -> MatchSummary {
    let name = |s: &SeatId| {
        state
            .blocs
            .iter()
            .find(|b| &b.seat == s)
            .map(|b| format!("{} ({})", s.0, b.name))
            .unwrap_or_else(|| s.0.clone())
    };
    // (weight, point): capitals and the victory always stay.
    let mut points: Vec<(i64, TurningPoint)> = Vec::new();
    for w in seasons.windows(2) {
        let (before, after) = (&w[0], &w[1]);
        for b in &state.blocs {
            let cap = &b.home_capital;
            let (was, now) = (before.owners.get(cap), after.owners.get(cap));
            if was == Some(&b.seat) && now.is_some_and(|n| n != &b.seat) {
                let taker = now.cloned().unwrap_or_else(|| b.seat.clone());
                points.push((
                    i64::MAX,
                    TurningPoint {
                        season: after.season,
                        kind: "capital_fell".into(),
                        text: format!(
                            "{} took {}'s home capital, {}.",
                            name(&taker),
                            b.seat.0,
                            b.name
                        ),
                        colour: taker,
                    },
                ));
            }
        }
        let (cb, ca) = (counts(&before.owners), counts(&after.owners));
        let seats: std::collections::BTreeSet<&SeatId> = cb.keys().chain(ca.keys()).collect();
        for s in seats {
            let d = ca.get(s).copied().unwrap_or(0) - cb.get(s).copied().unwrap_or(0);
            if d.abs() >= SWING_AT {
                let text = match d > 0 {
                    true => format!("{} gained {d} regions in one season.", name(s)),
                    false => format!("{} lost {} regions in one season.", name(s), -d),
                };
                points.push((
                    d.abs(),
                    TurningPoint {
                        season: after.season,
                        kind: "region_swing".into(),
                        text,
                        colour: s.clone(),
                    },
                ));
            }
        }
        let (lb, la) = (leader(&cb), leader(&ca));
        if let Some(l) = la.filter(|l| lb.as_ref() != Some(l)) {
            points.push((
                SWING_AT,
                TurningPoint {
                    season: after.season,
                    kind: "lead_change".into(),
                    text: format!("{} took the lead in land.", name(&l)),
                    colour: l,
                },
            ));
        }
    }
    if let Some(w) = &state.winner {
        let how = match state.path.as_deref() {
            Some("score") | None => "on score".to_owned(),
            Some(p) => format!("by {p}"),
        };
        points.push((
            i64::MAX,
            TurningPoint {
                season: seasons.last().map(|s| s.season).unwrap_or(state.season.0),
                kind: "victory".into(),
                text: format!("{} won {how}.", name(w)),
                colour: w.clone(),
            },
        ));
    }
    // Keep the biggest, then tell them in order.
    points.sort_by_key(|(w, p)| (std::cmp::Reverse(*w), p.season));
    points.truncate(MAX_TURNING_POINTS);
    let mut turning_points: Vec<TurningPoint> = points.into_iter().map(|(_, p)| p).collect();
    turning_points.sort_by_key(|p| (p.season, p.kind == "victory"));

    let mut blocs: Vec<_> = state.blocs.iter().collect();
    blocs.sort_by_key(|b| b.place);
    let score = blocs
        .iter()
        .map(|b| ScoreLine {
            colour: b.seat.clone(),
            place: b.place,
            total: b.score,
            parts: ScoreParts {
                regions: b.regions,
                land_pct: b.land_pct,
                renown: b.renown,
                stages: b.stages,
            },
        })
        .collect();
    let (start, end) = (
        seasons
            .first()
            .map(|s| counts(&s.owners))
            .unwrap_or_default(),
        seasons
            .last()
            .map(|s| counts(&s.owners))
            .unwrap_or_default(),
    );
    let swings = state
        .seats
        .iter()
        .map(|(s, _, _)| Swing {
            colour: s.clone(),
            regions_delta: end.get(s).copied().unwrap_or(0) - start.get(s).copied().unwrap_or(0),
        })
        .collect();
    MatchSummary {
        turning_points,
        score,
        pledges: Vec::new(),
        swings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MatchId, PublicBloc, Season, SeatKind};

    fn owners(season: u32, held: &[(&str, &str)]) -> SeasonOwners {
        SeasonOwners {
            season,
            owners: held
                .iter()
                .map(|(t, s)| (TerritoryId::new(*t), SeatId::new(*s)))
                .collect(),
        }
    }

    fn bloc(seat: &str, place: u8, cap: &str, name: &str, regions: u32) -> PublicBloc {
        PublicBloc {
            seat: SeatId::new(seat),
            name: name.into(),
            place,
            score: 100 - i64::from(place),
            capital: TerritoryId::new(cap),
            home_capital: TerritoryId::new(cap),
            progress: [0; 5],
            stages: 1,
            prosperity_streak: 0,
            renown: 5,
            alive: true,
            at_war: vec![],
            kind: SeatKind::House,
            agent: None,
            persona: None,
            capital_name: String::new(),
            regions,
            land_pct: 0,
        }
    }

    #[test]
    fn a_fallen_capital_a_swing_a_lead_change_and_the_win() {
        let s1 = owners(
            1,
            &[
                ("a", "red"),
                ("b", "red"),
                ("c", "blue"),
                ("d", "blue"),
                ("e", "blue"),
            ],
        );
        let s2 = owners(
            2,
            &[
                ("a", "red"),
                ("b", "red"),
                ("c", "red"),
                ("d", "red"),
                ("e", "red"),
            ],
        );
        let state = MatchState {
            id: MatchId::new("us-1"),
            country: String::new(),
            season: Season(2),
            seats: vec![
                (SeatId::new("red"), SeatKind::PlayerMcp, None),
                (SeatId::new("blue"), SeatKind::House, None),
            ],
            owners: vec![],
            seasons: 40,
            ended: true,
            winner: Some(SeatId::new("red")),
            path: Some("dominion".into()),
            blocs: vec![
                bloc("blue", 2, "c", "Dallas", 0),
                bloc("red", 1, "a", "Houston", 5),
            ],
        };
        let m = match_summary(&state, &[s1, s2]);
        let kinds: Vec<&str> = m.turning_points.iter().map(|p| p.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "capital_fell",
                "region_swing",
                "region_swing",
                "lead_change",
                "victory"
            ]
        );
        assert_eq!(
            m.turning_points[0].text,
            "red (Houston) took blue's home capital, Dallas."
        );
        assert_eq!(m.turning_points[4].text, "red (Houston) won by dominion.");
        assert_eq!(m.score[0].colour.0, "red");
        assert_eq!(m.swings[0].regions_delta, 3);
        assert_eq!(m.swings[1].regions_delta, -3);
        assert!(m.pledges.is_empty());
    }
}
