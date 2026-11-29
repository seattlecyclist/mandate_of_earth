//! The per-moment digest a seat's agent reads (spec §12), built from engine
//! state. Only engine numbers and engine text, except rivals' statements and
//! the player's directive, which are untrusted and fenced by the prompt builder.

use std::collections::BTreeMap;

use mandate_agents::prompt::{Digest, FrontLine, OrderLine, RegionLine, Standing};
use mandate_engine::{executor, military, Due, Fx, Match, SeasonEvent};
use mandate_types::SeatId;

use crate::bridge::seat;

/// Regions listed per side of the digest.
pub const MAX_REGIONS: usize = 8;
/// Frontier edges listed.
pub const MAX_FRONTS: usize = 12;
/// Recent events listed.
pub const MAX_EVENTS: usize = 10;

fn int(f: Fx) -> u32 {
    f.to_f64().round().clamp(0.0, u32::MAX as f64) as u32
}

/// Why a moment opened, in engine words.
pub fn why(d: Due) -> &'static str {
    match d {
        Due::Scheduled => "scheduled",
        Due::Shock => "a shock cost you more than 5% of your output",
        Due::Overtaken => "a rival overtook you in the standings",
        Due::War => "war was declared or peace was offered",
    }
}

fn line(m: &Match, r: usize) -> RegionLine {
    let (info, st) = (&m.map().regions[r], &m.state().regions[r]);
    let n = m.state().blocs.len();
    RegionLine {
        id: info.id.clone(),
        name: info.name.clone(),
        holder: ((st.owner as usize) < n).then(|| seat(st.owner as usize)),
        output: int(st.output),
        wellbeing: int(st.wellbeing).min(100) as u8,
        forces: int(st.forces),
        capital: m.state().blocs.iter().any(|b| b.capital as usize == r),
    }
}

/// Engine text for the events worth an agent's attention, newest first.
pub fn describe(m: &Match, events: &[SeasonEvent]) -> Vec<String> {
    let name = |r: u16| m.map().regions[r as usize].name.clone();
    let s = |b: u8| seat(b as usize).0;
    let mut out: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            SeasonEvent::WarDeclared { bloc, target } => {
                Some(format!("{} declared war on {}", s(*bloc), s(*target)))
            }
            SeasonEvent::Assault {
                bloc,
                region,
                won: true,
                ..
            } => Some(format!("{} took {}", s(*bloc), name(*region))),
            SeasonEvent::Ceded { region, from, to } => Some(format!(
                "{} ceded {} to {}",
                s(*from),
                name(*region),
                s(*to)
            )),
            SeasonEvent::PactBroken { bloc, .. } => Some(format!("{} broke a pact", s(*bloc))),
            SeasonEvent::Shock { region, hazard, .. } => {
                Some(format!("{hazard:?} hit {}", name(*region)).to_lowercase())
            }
            _ => None,
        })
        .collect();
    out.reverse();
    out.truncate(MAX_EVENTS);
    out
}

/// The digest for bloc `b`. `statements` are each seat's last public
/// statement, already cleaned; `recent` are this stretch's engine events.
pub fn digest(
    m: &Match,
    b: usize,
    due: Due,
    statements: &BTreeMap<SeatId, String>,
    recent: &[SeasonEvent],
    directive: Option<String>,
) -> Digest {
    let s = m.state();
    let mut standings = m.standings();
    standings.sort_by_key(|x| (x.bloc as usize != b, x.place));
    let lead = standings
        .iter()
        .map(|x| x.score)
        .max()
        .unwrap_or(Fx::ZERO)
        .max(Fx(1));
    let rec = |x: usize| s.blocs[x].record;
    let standings = standings
        .iter()
        .map(|x| {
            let i = x.bloc as usize;
            Standing {
                seat: seat(i),
                rank: x.place,
                score_permille: int(x.score.max(Fx::ZERO) * Fx::int(1000) / lead).min(1000) as u16,
                regions: s.regions.iter().filter(|r| r.owner as usize == i).count() as u32,
                kept: rec(i).kept as u32,
                broken: rec(i).broken as u32,
                statement: statements.get(&seat(i)).cloned().unwrap_or_default(),
                capital: Some(m.map().regions[s.blocs[i].capital as usize].id.clone()),
            }
        })
        .collect();
    let mut mine: Vec<usize> = (0..s.regions.len())
        .filter(|&r| s.regions[r].owner as usize == b)
        .collect();
    mine.sort_by_key(|&r| std::cmp::Reverse(s.regions[r].output));
    let mut border: Vec<usize> = mine
        .iter()
        .flat_map(|&r| m.map().adj[r].iter().map(|&x| x as usize))
        .filter(|&x| s.regions[x].owner as usize != b)
        .collect();
    border.sort_by_key(|&r| (std::cmp::Reverse(s.regions[r].output), r));
    border.dedup();
    Digest {
        season: s.season + 1,
        why: why(due).into(),
        standings,
        treasury: int(s.blocs[b].treasury),
        ap: executor::action_points(s, b).clamp(0, 255) as u8,
        frontier: s.blocs[b].stages,
        mine: mine.iter().take(MAX_REGIONS).map(|&r| line(m, r)).collect(),
        border: border
            .iter()
            .take(MAX_REGIONS)
            .map(|&r| line(m, r))
            .collect(),
        fronts: fronts(m, b),
        war_orders: war_orders(m, b),
        events: describe(m, recent),
        directive,
        current_policy: None,
    }
}

/// Bloc `b`'s frontier edges: enemy edges first, then by the neighbour's output
/// (highest first), then by region index. At most [`MAX_FRONTS`].
pub fn fronts(m: &Match, b: usize) -> Vec<FrontLine> {
    let (map, s) = (m.map(), m.state());
    let n = s.blocs.len();
    let mut edges = military::frontier(map, s, b);
    let enemy = |j: u16| s.at_war(b, s.regions[j as usize].owner as usize);
    edges.sort_by_key(|&(i, j)| {
        (
            !enemy(j),
            std::cmp::Reverse(s.regions[j as usize].output),
            j,
            i,
        )
    });
    edges
        .into_iter()
        .take(MAX_FRONTS)
        .map(|(i, j)| {
            let owner = s.regions[j as usize].owner as usize;
            FrontLine {
                from: map.regions[i as usize].id.clone(),
                to: map.regions[j as usize].id.clone(),
                holder: (owner < n).then(|| seat(owner)),
                enemy: enemy(j),
                link: military::is_link(map, i as usize, j as usize),
            }
        })
        .collect()
}

/// Where each of bloc `b`'s war orders stands, in priority order.
pub fn war_orders(m: &Match, b: usize) -> Vec<OrderLine> {
    let (map, s) = (m.map(), m.state());
    let id = |r: u16| map.regions[r as usize].id.clone();
    s.blocs[b]
        .policy
        .orders
        .iter()
        .zip(military::order_status(map, s, b))
        .filter_map(|(chain, st)| {
            Some(OrderLine {
                to: id(*chain.last()?),
                step: (st.step + 1).min(255) as u8,
                steps: chain.len().min(255) as u8,
                goal: st.goal.map(id),
                striking: st.target.map(id),
                state: match (st.goal, st.target) {
                    (None, _) => "done",
                    (Some(_), Some(_)) => "advancing",
                    (Some(_), None) => "blocked",
                }
                .into(),
            })
        })
        .collect()
}
