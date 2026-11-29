//! Translation between the engine and the agents crate.
//!
//! * [`context`] builds the [`MomentContext`] a seat's answer is validated
//!   against, from engine state.
//! * [`propose_inputs`] and [`respond_inputs`] turn validated answers into
//!   engine [`MomentInput`]s. They never fail: anything the engine would not
//!   accept now is dropped, so a hostile answer can only lose its own moves.

use std::collections::BTreeMap;

use mandate_agents::moment::{
    AidWhen, BidStyle, IncomingOffer, MomentContext, TributeDirection, ValidOffer, ValidPolicy,
    ValidPropose, ValidRespond,
};
use mandate_engine::{
    diplomacy, Fx, Map, Match, MomentInput, Offer, OfferInput, Policy, PolicyInput, SeasonEvent,
};
use mandate_types::{Hazard, SeatId, Sector, TerritoryId};

/// Seat names by bloc index. A match has at most eight blocs.
pub const SEATS: [&str; 8] = [
    "red", "blue", "green", "gold", "teal", "plum", "rust", "slate",
];

/// Fund project types offered to agents; the engine's fund round takes any.
pub const PROJECT_TYPES: [&str; 2] = ["link", "hub"];

/// The seat id of bloc `b`.
pub fn seat(b: usize) -> SeatId {
    SeatId::new(SEATS[b])
}

/// The bloc index of a seat id, if it names a bloc of a match with `blocs` seats.
pub fn bloc(seat: &SeatId, blocs: usize) -> Option<usize> {
    SEATS[..blocs.min(SEATS.len())]
        .iter()
        .position(|s| *s == seat.0)
}

/// Offer ids shown to agents, so engine ids never need parsing from free text.
pub fn offer_id(engine_id: u32) -> String {
    format!("o{engine_id}")
}

fn name<T: serde::Serialize>(v: T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(s.into())).ok()
}

fn region(map: &Map, r: u16) -> TerritoryId {
    map.regions[r as usize].id.clone()
}

/// An engine offer as the agents crate describes it to the recipient.
fn describe(map: &Map, o: &Offer) -> ValidOffer {
    let pm = |f: mandate_engine::Fx| (f.to_f64() * 1000.0).round().clamp(0.0, 1000.0) as u16;
    match o {
        Offer::CorridorPact { a, b, split } => ValidOffer::CorridorPact {
            a: region(map, *a),
            b: region(map, *b),
            split_permille: pm(*split),
        },
        Offer::FundCoalition { seasons } => ValidOffer::FundCoalition {
            project: PROJECT_TYPES[0].into(),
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
            cede: cede.map(|r| region(map, r)),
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
            cede: cede.iter().map(|&r| region(map, r)).collect(),
            demand: demand.iter().map(|&r| region(map, r)).collect(),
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
    }
}

/// The context bloc `b`'s answer is validated against at moment `moment_id`.
/// Offers to the seat are the engine's pending offers addressed to it.
pub fn context(m: &Match, b: usize, moment_id: &str) -> MomentContext {
    let (map, s) = (m.map(), m.state());
    let n = s.blocs.len();
    let holder = |o: u8| ((o as usize) < n).then(|| seat(o as usize));
    MomentContext {
        moment_id: moment_id.into(),
        me: seat(b),
        rivals: (0..n)
            .filter(|&x| x != b && s.blocs[x].alive)
            .map(seat)
            .collect(),
        at_war_with: (0..n).filter(|&x| s.at_war(b, x)).map(seat).collect(),
        regions: s
            .regions
            .iter()
            .enumerate()
            .map(|(i, r)| (region(map, i as u16), holder(r.owner)))
            .collect(),
        sectors: Sector::ALL.iter().map(name).collect(),
        hazards: Hazard::ALL.iter().map(name).collect(),
        project_types: PROJECT_TYPES.iter().map(|x| x.to_string()).collect(),
        offers_to_me: s
            .pending
            .iter()
            .filter(|p| p.to as usize == b)
            .map(|p| IncomingOffer {
                id: offer_id(p.id),
                from: seat(p.from as usize),
                terms: describe(map, &p.offer),
            })
            .collect(),
        embargoing: (0..n)
            .filter(|&x| s.embargo[b] & (1 << x) != 0)
            .map(seat)
            .collect(),
    }
}

/// The engine's untrusted policy form of a validated policy. The engine
/// validates it again against the map.
pub fn policy_input(p: &ValidPolicy) -> PolicyInput {
    let f = |pm: u16| pm as f64 / 1000.0;
    let names = ["invest", "link", "fortify", "found", "care", "military"];
    let weights: BTreeMap<String, f64> = names
        .iter()
        .zip(p.weights.as_array())
        .map(|(k, v)| (k.to_string(), f(v)))
        .collect();
    PolicyInput {
        weights,
        sector_focus: p.sector_focus.iter().filter_map(|s| parse(s)).collect(),
        targets: p.targets.iter().map(|t| t.0.clone()).collect(),
        fortify_hazards: p.fortify_hazards.iter().filter_map(|s| parse(s)).collect(),
        reserve: f(p.reserve_permille),
        fund_bid: match p.fund_bid.as_ref().map(|b| b.style) {
            Some(BidStyle::Merit) => mandate_engine::BidStyle::Return,
            _ => mandate_engine::BidStyle::Need,
        },
        // Every push is a war order: its waypoints, then its objective.
        fronts: vec![],
        hold: p.war.hold.iter().map(|x| x.0.clone()).collect(),
        orders: p.war.push.iter().map(|x| x.chain()).collect(),
    }
}

fn offer_input(o: &ValidOffer, blocs: usize) -> Option<OfferInput> {
    let f = |pm: u16| pm as f64 / 1000.0;
    Some(match o {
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
            against: bloc(against, blocs)? as u8,
        },
        ValidOffer::Ceasefire { seasons } => OfferInput::Ceasefire { seasons: *seasons },
        // The engine hands one region to the other side: what the proposer cedes, else what it demands.
        ValidOffer::Peace { cede, demand } => OfferInput::Peace {
            cede: cede.as_ref().or(demand.as_ref()).map(|r| r.0.clone()),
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
            against: bloc(against, blocs)? as u8,
        },
    })
}

/// Apply a seat's validated propose output: policy, war declarations, then
/// offers. Returns the engine offer ids it made. Illegal parts are skipped.
pub fn apply_propose(m: &mut Match, b: usize, p: &ValidPropose) -> Vec<u32> {
    apply_propose_ev(m, b, p, &mut Vec::new())
}

/// [`apply_propose`], also collecting the engine events it caused (war
/// declarations and offers) into `ev`.
pub fn apply_propose_ev(
    m: &mut Match,
    b: usize,
    p: &ValidPropose,
    ev: &mut Vec<SeasonEvent>,
) -> Vec<u32> {
    let n = m.state().blocs.len();
    if let Some(pol) = &p.policy {
        let policy = Policy::from_input(&policy_input(pol), m.map());
        let _ = m.apply(b, MomentInput::Policy { policy });
        for target in pol.war.declare_war_on.iter().filter_map(|s| bloc(s, n)) {
            if let Ok(e) = m.apply(
                b,
                MomentInput::DeclareWar {
                    target: target as u8,
                },
            ) {
                ev.extend(e);
            }
        }
        let embargo = |list: &[mandate_types::SeatId], on: bool| {
            list.iter()
                .filter_map(|s| bloc(s, n))
                .map(move |target| MomentInput::Embargo {
                    target: target as u8,
                    on,
                })
                .collect::<Vec<_>>()
        };
        let changes = embargo(&pol.war.lift_embargo, false)
            .into_iter()
            .chain(embargo(&pol.war.embargo, true));
        for input in changes {
            if let Ok(e) = m.apply(b, input) {
                ev.extend(e);
            }
        }
        let voters: Vec<usize> = pol.war.lobby.iter().filter_map(|s| bloc(s, n)).collect();
        if !voters.is_empty() {
            let each = m.state().blocs[b].influence / Fx::int(voters.len() as i64);
            for v in voters {
                let input = MomentInput::Lobby {
                    voter: v as u8,
                    spend: each,
                };
                if let Ok(e) = m.apply(b, input) {
                    ev.extend(e);
                }
            }
        }
    }
    let mut made = Vec::new();
    for o in &p.offers {
        let (Some(to), Some(input)) = (bloc(&o.to, n), offer_input(&o.terms, n)) else {
            continue;
        };
        if to != b && diplomacy::validate(m.map(), m.state(), b, to, &input).is_some() {
            if let Ok(id) = m.offer(b, to, &input) {
                if let Some(p) = m.state().pending.iter().find(|p| p.id == id) {
                    ev.push(SeasonEvent::OfferMade {
                        id,
                        from: p.from,
                        to: p.to,
                        offer: p.offer.clone(),
                    });
                }
                made.push(id);
            }
        }
    }
    made
}

/// Apply a seat's validated answers to offers addressed to it. Answers name
/// offers by [`offer_id`]; unknown ids are skipped, and so are offers to other seats.
pub fn apply_respond(m: &mut Match, b: usize, r: &ValidRespond) {
    apply_respond_ev(m, b, r, &mut Vec::new());
}

/// [`apply_respond`], also collecting the engine events it caused (answers,
/// payments, ceded regions) into `ev`.
pub fn apply_respond_ev(m: &mut Match, b: usize, r: &ValidRespond, ev: &mut Vec<SeasonEvent>) {
    for a in &r.answers {
        let Some(id) = a
            .offer_id
            .strip_prefix('o')
            .and_then(|x| x.parse::<u32>().ok())
        else {
            continue;
        };
        if m.state()
            .pending
            .iter()
            .any(|p| p.id == id && p.to as usize == b)
        {
            if let Ok(e) = m.apply(
                b,
                MomentInput::Answer {
                    offer: id,
                    accept: a.accept,
                },
            ) {
                ev.extend(e);
            }
        }
    }
}
