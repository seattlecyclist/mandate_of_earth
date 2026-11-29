//! Plays a bloc with one of the five scripted house personas: builds the
//! agent's moment view from engine state, runs the scripted rules through the
//! same validator a model reply goes through, and applies the result.
//!
//! Vocabulary note: agents say `make` where the engine says `making`, `merit`
//! where it says `return`; fund project types have no engine counterpart yet.

use crate::Res;
use mandate_agents::moment::*;
use mandate_agents::persona::Persona;
use mandate_agents::prompt::{Digest, RegionLine, Standing};
use mandate_agents::{scripted, validate_propose, validate_respond};
use mandate_engine::diplomacy::Offer;
use mandate_engine::{BidStyle as EngineBid, Match, MomentInput, OfferInput, PolicyInput};
use mandate_types::{Hazard, SeatId, Sector, TerritoryId};
use std::collections::BTreeMap;

const NAMES: [&str; 8] = [
    "red", "blue", "green", "gold", "violet", "teal", "amber", "slate",
];

fn seat(b: usize) -> SeatId {
    SeatId::new(NAMES[b])
}

fn bloc_of(s: &SeatId) -> Option<u8> {
    NAMES.iter().position(|n| *n == s.0).map(|i| i as u8)
}

/// What the agent sees at a moment for `bloc`, with `offers` addressed to it.
fn view(m: &Match, bloc: usize, offers: Vec<IncomingOffer>) -> (MomentContext, Digest) {
    let (s, map) = (m.state(), m.map());
    let alive: Vec<usize> = (0..s.blocs.len()).filter(|&b| s.blocs[b].alive).collect();
    let id = |i: usize| map.regions[i].id.clone();
    let regions: BTreeMap<TerritoryId, Option<SeatId>> = (0..map.len())
        .map(|i| (id(i), Some(seat(s.regions[i].owner as usize))))
        .collect();
    let ctx = MomentContext {
        moment_id: format!("m{}", s.season),
        me: seat(bloc),
        rivals: alive
            .iter()
            .filter(|&&b| b != bloc)
            .map(|&b| seat(b))
            .collect(),
        at_war_with: alive
            .iter()
            .filter(|&&b| s.at_war(bloc, b))
            .map(|&b| seat(b))
            .collect(),
        regions,
        sectors: ["energy", "farming", "know", "make", "trade", "visitors"]
            .map(String::from)
            .into(),
        hazards: ["storm", "flood", "quake", "fire", "drought"]
            .map(String::from)
            .into(),
        project_types: ["link", "hub", "levee"].map(String::from).into(),
        offers_to_me: offers,
        embargoing: alive
            .iter()
            .filter(|&&b| s.embargo[bloc] & (1 << b) != 0)
            .map(|&b| seat(b))
            .collect(),
    };
    let line = |i: usize| RegionLine {
        id: id(i),
        name: map.regions[i].name.clone(),
        holder: Some(seat(s.regions[i].owner as usize)),
        output: s.regions[i].output.to_f64() as u32,
        wellbeing: s.regions[i].wellbeing.to_f64() as u8,
        forces: s.regions[i].forces.to_f64() as u32,
        capital: s.blocs[s.regions[i].owner as usize].capital as usize == i,
    };
    let top = |mut v: Vec<usize>| {
        v.sort_by_key(|&i| (std::cmp::Reverse(s.regions[i].output), i));
        v.into_iter().take(12).map(line).collect::<Vec<_>>()
    };
    let mine: Vec<usize> = (0..map.len())
        .filter(|&i| s.regions[i].owner as usize == bloc)
        .collect();
    let mut border: Vec<usize> = mine
        .iter()
        .flat_map(|&i| map.adj[i].iter().map(|&j| j as usize))
        .filter(|&j| s.regions[j].owner as usize != bloc)
        .collect();
    border.sort_unstable();
    border.dedup();
    let st = m.standings();
    let lead = st
        .iter()
        .map(|x| x.score.to_f64())
        .fold(f64::MIN, f64::max)
        .max(1e-9);
    let standings = st
        .iter()
        .map(|x| {
            let b = x.bloc as usize;
            Standing {
                seat: seat(b),
                rank: x.place,
                score_permille: (x.score.to_f64().max(0.0) / lead * 1000.0) as u16,
                regions: s.regions.iter().filter(|r| r.owner as usize == b).count() as u32,
                kept: s.blocs[b].record.kept as u32,
                broken: s.blocs[b].record.broken as u32,
                trust: mandate_engine::diplomacy::trust(s, b),
                statement: String::new(),
                capital: Some(id(s.blocs[b].capital as usize)),
            }
        })
        .collect();
    let digest = Digest {
        season: s.season,
        why: "scheduled".into(),
        standings,
        treasury: s.blocs[bloc].treasury.to_f64() as u32,
        ap: 4,
        frontier: s.blocs[bloc].stages,
        mine: top(mine),
        border: top(border),
        fronts: vec![],
        war_orders: vec![],
        events: vec![],
        directive: None,
        current_policy: None,
    };
    (ctx, digest)
}

fn sector(n: &str) -> Option<Sector> {
    let n = if n == "make" { "making" } else { n };
    serde_json::from_value(n.into()).ok()
}

fn policy(p: &ValidPolicy) -> PolicyInput {
    let names = ["invest", "link", "fortify", "found", "care", "military"];
    PolicyInput {
        weights: names
            .iter()
            .zip(p.weights.as_array())
            .map(|(n, w)| (n.to_string(), w as f64 / 1000.0))
            .collect(),
        sector_focus: p.sector_focus.iter().filter_map(|s| sector(s)).collect(),
        targets: p.targets.iter().map(|t| t.0.clone()).collect(),
        fortify_hazards: p
            .fortify_hazards
            .iter()
            .filter_map(|h| serde_json::from_value::<Hazard>(h.as_str().into()).ok())
            .collect(),
        reserve: p.reserve_permille as f64 / 1000.0,
        fund_bid: match p.fund_bid.as_ref().map(|f| f.style) {
            Some(mandate_agents::moment::BidStyle::Merit) => EngineBid::Return,
            _ => EngineBid::Need,
        },
        fronts: vec![],
        hold: p.war.hold.iter().map(|x| x.0.clone()).collect(),
        orders: p.war.push.iter().map(|x| x.chain()).collect(),
    }
}

fn offer_input(o: &ValidOffer) -> OfferInput {
    let f = |p: u16| p as f64 / 1000.0;
    match o {
        ValidOffer::CorridorPact {
            a,
            b,
            split_permille,
        } => OfferInput::CorridorPact {
            a: a.0.clone(),
            b: b.0.clone(),
            split: f(*split_permille),
        },
        ValidOffer::FundCoalition { seasons, .. } => {
            OfferInput::FundCoalition { seasons: *seasons }
        }
        ValidOffer::BorderTruce { seasons } => OfferInput::BorderTruce { seasons: *seasons },
        ValidOffer::AidTransfer {
            share_permille,
            when,
        } => OfferInput::AidTransfer {
            share: f(*share_permille),
            after_shock: *when == AidWhen::AfterShock,
        },
        ValidOffer::Alliance { against } => OfferInput::Alliance {
            against: bloc_of(against).unwrap_or(u8::MAX),
        },
        ValidOffer::Ceasefire { seasons } => OfferInput::Ceasefire { seasons: *seasons },
        ValidOffer::Peace { cede, .. } => OfferInput::Peace {
            cede: cede.as_ref().map(|c| c.0.clone()),
        },
        ValidOffer::Tribute {
            share_permille,
            seasons,
            direction,
        } => OfferInput::Tribute {
            proposer_pays: *direction == TributeDirection::Pay,
            share: f(*share_permille),
            seasons: *seasons,
        },
        ValidOffer::DefensePact { seasons } => OfferInput::DefensePact { seasons: *seasons },
        ValidOffer::PeaceTreaty {
            cede,
            demand,
            reparations_permille,
            seasons,
            direction,
        } => OfferInput::PeaceTreaty {
            cede: cede.iter().map(|r| r.0.clone()).collect(),
            demand: demand.iter().map(|r| r.0.clone()).collect(),
            reparations: f(*reparations_permille),
            seasons: *seasons,
            proposer_pays: *direction == TributeDirection::Pay,
        },
        ValidOffer::Embargo { against } => OfferInput::Embargo {
            against: bloc_of(against).unwrap_or(u8::MAX),
        },
    }
}

/// What a pending engine offer looks like to the agent that must answer it.
fn incoming(m: &Match, p: &mandate_engine::diplomacy::Pending) -> IncomingOffer {
    let id = |r: u16| m.map().regions[r as usize].id.clone();
    let pm = |x: mandate_engine::Fx| (x.to_f64() * 1000.0).round() as u16;
    let terms = match &p.offer {
        Offer::CorridorPact { a, b, split } => ValidOffer::CorridorPact {
            a: id(*a),
            b: id(*b),
            split_permille: pm(*split),
        },
        Offer::FundCoalition { seasons } => ValidOffer::FundCoalition {
            project: "link".into(),
            seasons: *seasons,
        },
        Offer::BorderTruce { seasons } => ValidOffer::BorderTruce { seasons: *seasons },
        Offer::AidTransfer { share, after_shock } => ValidOffer::AidTransfer {
            share_permille: pm(*share),
            when: if *after_shock {
                AidWhen::AfterShock
            } else {
                AidWhen::Now
            },
        },
        Offer::Alliance { against } => ValidOffer::Alliance {
            against: seat(*against as usize),
        },
        Offer::Ceasefire { seasons } => ValidOffer::Ceasefire { seasons: *seasons },
        Offer::Peace { cede } => ValidOffer::Peace {
            cede: cede.map(id),
            demand: None,
        },
        Offer::Tribute {
            proposer_pays,
            share,
            seasons,
        } => ValidOffer::Tribute {
            share_permille: pm(*share),
            seasons: *seasons,
            direction: if *proposer_pays {
                TributeDirection::Pay
            } else {
                TributeDirection::Demand
            },
        },
        Offer::DefensePact { seasons } => ValidOffer::DefensePact { seasons: *seasons },
        Offer::PeaceTreaty {
            cede,
            demand,
            share,
            seasons,
            proposer_pays,
        } => ValidOffer::PeaceTreaty {
            cede: cede.iter().map(|&r| id(r)).collect(),
            demand: demand.iter().map(|&r| id(r)).collect(),
            reparations_permille: pm(*share),
            seasons: *seasons,
            direction: if *proposer_pays {
                TributeDirection::Pay
            } else {
                TributeDirection::Demand
            },
        },
        Offer::Embargo { against } => ValidOffer::Embargo {
            against: seat(*against as usize),
        },
    };
    IncomingOffer {
        id: format!("o{}", p.id),
        from: seat(p.from as usize),
        terms,
    }
}

/// Propose phase: set the policy, declare wars, make offers.
pub fn propose(persona: Persona, m: &mut Match, bloc: usize) -> Res<()> {
    propose_with(m, bloc, |c, d| scripted::propose(persona, c, d))
}

/// Propose phase with any scripted rule, such as the eval-only rusher.
pub fn propose_with(
    m: &mut Match,
    bloc: usize,
    rule: impl Fn(&MomentContext, &Digest) -> ProposeOutput,
) -> Res<()> {
    let (ctx, d) = view(m, bloc, vec![]);
    let json = serde_json::to_string(&rule(&ctx, &d)).map_err(|e| e.to_string())?;
    let (v, _) = validate_propose(&json, &ctx);
    if let Some(p) = &v.policy {
        m.set_policy(bloc, &policy(p)).map_err(|e| e.to_string())?;
        for t in p.war.declare_war_on.iter().filter_map(bloc_of) {
            m.apply(bloc, MomentInput::DeclareWar { target: t })
                .map_err(|e| e.to_string())?;
        }
        let lift = p.war.lift_embargo.iter().map(|t| (t, false));
        for (t, on) in lift.chain(p.war.embargo.iter().map(|t| (t, true))) {
            if let Some(target) = bloc_of(t) {
                m.apply(bloc, MomentInput::Embargo { target, on })
                    .map_err(|e| e.to_string())?;
            }
        }
        let voters: Vec<u8> = p.war.lobby.iter().filter_map(bloc_of).collect();
        if !voters.is_empty() {
            let each =
                m.state().blocs[bloc].influence / mandate_engine::Fx::int(voters.len() as i64);
            for voter in voters {
                m.apply(bloc, MomentInput::Lobby { voter, spend: each })
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    for o in &v.offers {
        if let Some(to) = bloc_of(&o.to) {
            // An offer the engine finds illegal right now is simply not made.
            let _ = m.offer(bloc, to as usize, &offer_input(&o.terms));
        }
    }
    Ok(())
}

/// Respond phase: answer every offer waiting for `bloc`.
pub fn respond(persona: Persona, m: &mut Match, bloc: usize) -> Res<()> {
    let pending: Vec<_> = m
        .state()
        .pending
        .iter()
        .filter(|p| p.to as usize == bloc)
        .cloned()
        .collect();
    if pending.is_empty() {
        return Ok(());
    }
    let offers: Vec<IncomingOffer> = pending.iter().map(|p| incoming(m, p)).collect();
    let (ctx, d) = view(m, bloc, offers);
    let json =
        serde_json::to_string(&scripted::respond(persona, &ctx, &d)).map_err(|e| e.to_string())?;
    let (v, _) = validate_respond(&json, &ctx);
    for (p, a) in pending.iter().zip(&v.answers) {
        m.apply(
            bloc,
            MomentInput::Answer {
                offer: p.id,
                accept: a.accept,
            },
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
