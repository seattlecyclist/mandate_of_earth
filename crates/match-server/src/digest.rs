//! The per-moment digest a seat's agent reads (spec §12), built from engine
//! state. Only engine numbers and engine text, except rivals' statements and
//! the player's directive, which are untrusted and fenced by the prompt builder.

use std::collections::BTreeMap;

use mandate_agents::prompt::{Digest, FrontLine, OrderLine, RegionLine, Standing};
use mandate_engine::{diplomacy, executor, military, Due, Fx, Match, Path, SeasonEvent};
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
        Due::Threat => "a rival is close to winning",
        Due::Final => "the final sprint before season 35",
        Due::Capital => "your capital was taken or is outnumbered by enemy forces next to it",
    }
}

/// One line per victory path saying what stands between bloc `b` and it, in
/// [`Path`] order (dominion, ascendancy, renown, prosperity, concord).
pub fn path_notes(m: &Match, b: usize) -> Vec<String> {
    let season = m.state().season;
    let pct = |f: Fx| format!("{:.1}%", f.to_f64() * 100.0);
    let names = |v: &[u8]| {
        v.iter()
            .map(|&o| seat(o as usize).0)
            .collect::<Vec<_>>()
            .join(", ")
    };
    m.diagnose(b)
        .iter()
        .map(|d| {
            let mut parts = Vec::new();
            if d.opens > season && d.path != Path::Concord {
                parts.push(format!("opens season {}", d.opens));
            }
            match d.path {
                Path::Dominion => {
                    let mut x = format!(
                        "holds {} of rival land by output, needs {}",
                        pct(d.have),
                        pct(d.need)
                    );
                    if !d.missing.is_empty() {
                        x += &format!(", or every rival capital (missing {})", names(&d.missing));
                    }
                    parts.push(x);
                }
                Path::Ascendancy => {
                    parts.push(format!("Frontier {:.1} of 5 stages", d.have.to_f64()))
                }
                Path::Renown => parts.push(format!(
                    "{:.2}x {}, needs {:.2}x",
                    d.have.to_f64(),
                    names(&d.missing),
                    d.need.to_f64()
                )),
                Path::Prosperity => {
                    parts.push(format!(
                        "home land {} of output, needs {}",
                        pct(d.have),
                        pct(d.need)
                    ));
                    if !d.content {
                        parts.push("blocked: people are worse off than at the start".into());
                    }
                    parts.push(format!("streak {} of {}", d.streak.0, d.streak.1));
                }
                Path::Concord => {
                    if season < d.opens {
                        parts.push(format!("vote at season {}", d.opens));
                    } else {
                        parts.push("the vote has passed".into());
                    }
                    let mut x = format!("lasting pacts with {} of {} rivals", d.pacts.0, d.pacts.1);
                    if !d.missing.is_empty() {
                        x += &format!(" (missing {})", names(&d.missing));
                    }
                    parts.push(x);
                    if d.stands {
                        parts.push(format!(
                            "standing: would get {} of the Assembly, needs over 60%",
                            pct(d.have)
                        ));
                    } else {
                        parts.push("not standing: needs lasting pacts with half its rivals".into());
                    }
                    parts.push(format!(
                        "influence {:.0} to lobby with",
                        d.influence.to_f64()
                    ));
                }
                Path::Score => {}
            }
            format!(
                "{}: {}",
                format!("{:?}", d.path).to_lowercase(),
                parts.join("; ")
            )
        })
        .collect()
}

/// Engine text for rivals of `b` that came within reach of a victory path this season.
pub fn threats(m: &Match, b: usize) -> Vec<String> {
    let mut out = Vec::new();
    for &(c, taken) in &m.state().capital_alerts {
        if c as usize == b {
            let name = &m.map().regions[m.state().blocs[b].capital as usize].name;
            out.push(if taken {
                format!("your capital fell; it moved to {name}")
            } else {
                format!("enemy forces next to your capital {name} outnumber its garrison")
            });
        }
    }
    out.extend(threat_lines(&m.state().threats, b));
    out
}

fn threat_lines(threats: &[(u8, Path)], b: usize) -> Vec<String> {
    threats
        .iter()
        .filter(|(r, _)| *r as usize != b)
        .map(|(r, p)| format!("{} is close to winning by {p:?}", seat(*r as usize).0))
        .collect()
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
            SeasonEvent::Lobbied { bloc, voter } => Some(format!(
                "{} lobbied {} for its Assembly vote",
                s(*bloc),
                s(*voter)
            )),
            SeasonEvent::Embargo { bloc, target, on } => Some(format!(
                "{} {} an embargo on {}",
                s(*bloc),
                if *on { "started" } else { "lifted" },
                s(*target)
            )),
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
                trust: diplomacy::trust(s, i),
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
        why: match threats(m, b) {
            t if matches!(due, Due::Threat | Due::Capital) && !t.is_empty() => t.join("; "),
            _ => why(due).into(),
        },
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
        events: {
            let mut e = threats(m, b);
            e.extend(describe(m, recent));
            e.truncate(MAX_EVENTS);
            e
        },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threat_lines_name_the_rival_and_path_but_not_yourself() {
        let t = [(3, Path::Renown), (1, Path::Ascendancy)];
        assert_eq!(
            threat_lines(&t, 1),
            vec!["gold is close to winning by Renown".to_string()]
        );
        assert_eq!(threat_lines(&t, 0).len(), 2);
    }
}
