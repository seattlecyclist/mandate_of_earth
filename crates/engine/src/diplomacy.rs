//! Diplomacy at moments (spec §6 "Diplomacy at moments" and §2 "Diplomacy
//! around war"). Agents choose from fixed offer types; the engine applies
//! accepted offers as binding terms. Agents can never change numbers or rules.

use crate::events::SeasonEvent;
use crate::fixed::Fx;
use crate::hash::StateHasher;
use crate::map::Map;
use crate::military;
use crate::state::State;
use crate::tuning::Tuning;

/// An offer as a model writes it (untrusted). Region ids are strings; numbers are clamped.
#[allow(missing_docs)] // variant docs describe the fields
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OfferInput {
    /// Build a shared corridor between `a` (proposer's region) and `b` (recipient's), proposer paying `split`.
    CorridorPact { a: String, b: String, split: f64 },
    /// Bid jointly in the fund round for `seasons` (2 to 10).
    FundCoalition { seasons: u32 },
    /// Neither side pulls the other's residents with border care, for `seasons`.
    BorderTruce { seasons: u32 },
    /// Pay `share` (up to 0.1) of treasury now, or after the recipient's next shock.
    AidTransfer { share: f64, after_shock: bool },
    /// The recipient joins the proposer's war against bloc `against`.
    Alliance { against: u8 },
    /// Stop fighting for `seasons`.
    Ceasefire { seasons: u32 },
    /// End the war; optionally hand over `cede` (a region either side holds) to the other side.
    Peace { cede: Option<String> },
    /// The payer gives `share` (up to 0.2) of its income each season for `seasons` (1 to 10).
    Tribute {
        proposer_pays: bool,
        share: f64,
        seasons: u32,
    },
}

/// A validated offer. This is what the log stores.
#[allow(missing_docs)] // fields mirror OfferInput
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Offer {
    CorridorPact {
        a: u16,
        b: u16,
        split: Fx,
    },
    FundCoalition {
        seasons: u32,
    },
    BorderTruce {
        seasons: u32,
    },
    AidTransfer {
        share: Fx,
        after_shock: bool,
    },
    Alliance {
        against: u8,
    },
    Ceasefire {
        seasons: u32,
    },
    Peace {
        cede: Option<u16>,
    },
    Tribute {
        proposer_pays: bool,
        share: Fx,
        seasons: u32,
    },
}

/// Kinds of standing pact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PactKind {
    /// Joint fund bids (+25%).
    Coalition,
    /// No border care against each other.
    Truce,
    /// Allies in war.
    Alliance,
    /// No war until it ends.
    Ceasefire,
    /// `a` pays `b` a share of income each season.
    Tribute,
    /// `a` pays `b` once, after `b`'s next shock.
    PendingAid,
}

/// A standing agreement between blocs `a` and `b`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pact {
    /// Id, unique in the match.
    pub id: u32,
    /// Kind.
    pub kind: PactKind,
    /// First party (the payer for tribute and aid).
    pub a: u8,
    /// Second party.
    pub b: u8,
    /// Last season it covers (inclusive); `u32::MAX` for open-ended.
    pub until: u32,
    /// Payment share for tribute and aid.
    pub share: Fx,
}

/// An offer waiting for an answer within the current moment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    /// Id the recipient answers.
    pub id: u32,
    /// Proposer.
    pub from: u8,
    /// Recipient.
    pub to: u8,
    /// Terms.
    pub offer: Offer,
}

fn seasons(n: u32, lo: u32, hi: u32) -> u32 {
    n.clamp(lo, hi)
}

/// Validate an untrusted offer from `from` to `to`. `None` if it names unknown or wrong regions.
pub fn validate(map: &Map, s: &State, from: usize, to: usize, o: &OfferInput) -> Option<Offer> {
    let n = s.blocs.len();
    if from == to || to >= n || !s.blocs[to].alive || !s.blocs[from].alive {
        return None;
    }
    let owned = |id: &str, b: usize| {
        map.find(id)
            .filter(|&i| s.regions[i as usize].owner as usize == b)
    };
    Some(match o {
        OfferInput::CorridorPact { a, b, split } => {
            let (a, b) = (owned(a, from)?, owned(b, to)?);
            map.adj[a as usize].contains(&b).then_some(())?;
            Offer::CorridorPact {
                a,
                b,
                split: Fx::from_f64(*split).clamp(Fx::ratio(3, 10), Fx::ratio(7, 10)),
            }
        }
        OfferInput::FundCoalition { seasons: k } => Offer::FundCoalition {
            seasons: seasons(*k, 2, 10),
        },
        OfferInput::BorderTruce { seasons: k } => Offer::BorderTruce {
            seasons: seasons(*k, 1, 20),
        },
        OfferInput::AidTransfer { share, after_shock } => Offer::AidTransfer {
            share: Fx::from_f64(*share).clamp(Fx::ZERO, Fx::ratio(1, 10)),
            after_shock: *after_shock,
        },
        OfferInput::Alliance { against } => {
            let x = *against as usize;
            (x < n && x != from && x != to && s.at_war(from, x)).then_some(())?;
            Offer::Alliance { against: *against }
        }
        OfferInput::Ceasefire { seasons: k } => {
            s.at_war(from, to).then_some(())?;
            Offer::Ceasefire {
                seasons: seasons(*k, 1, 20),
            }
        }
        OfferInput::Peace { cede } => {
            s.at_war(from, to).then_some(())?;
            let cede = match cede {
                Some(id) => Some(owned(id, from).or_else(|| owned(id, to))?),
                None => None,
            };
            Offer::Peace { cede }
        }
        OfferInput::Tribute {
            proposer_pays,
            share,
            seasons: k,
        } => Offer::Tribute {
            proposer_pays: *proposer_pays,
            share: Fx::from_f64(*share).clamp(Fx::ZERO, Fx::ratio(2, 10)),
            seasons: seasons(*k, 1, 10),
        },
    })
}

fn add_pact(s: &mut State, kind: PactKind, a: usize, b: usize, until: u32, share: Fx) -> u32 {
    let id = s.next_id;
    s.next_id += 1;
    s.pacts.push(Pact {
        id,
        kind,
        a: a as u8,
        b: b as u8,
        until,
        share,
    });
    id
}

/// True if `a` and `b` share an active pact of `kind` (either direction).
pub fn has_pact(s: &State, kind: PactKind, a: usize, b: usize) -> bool {
    s.pacts.iter().any(|p| {
        p.kind == kind
            && ((p.a as usize, p.b as usize) == (a, b) || (p.a as usize, p.b as usize) == (b, a))
    })
}

/// Apply an accepted offer. Returns false if its terms can no longer be met (then nothing changes).
pub fn accept(
    map: &Map,
    t: &Tuning,
    s: &mut State,
    p: &Pending,
    ev: &mut Vec<SeasonEvent>,
) -> bool {
    let (from, to) = (p.from as usize, p.to as usize);
    let now = s.season;
    match &p.offer {
        Offer::CorridorPact { a, b, split } => {
            let (ai, bi) = (*a as usize, *b as usize);
            if s.regions[ai].owner as usize != from || s.regions[bi].owner as usize != to {
                return false;
            }
            let terrain = (map.regions[ai].terrain + map.regions[bi].terrain) / Fx::int(2);
            let cost = (s.bloc_output(from) + s.bloc_output(to)) / Fx::int(2)
                * Fx::ratio(1, 100)
                * terrain;
            let (pa, pb) = (cost * *split, cost - cost * *split);
            if s.blocs[from].treasury < pa || s.blocs[to].treasury < pb {
                return false;
            }
            s.blocs[from].treasury -= pa;
            s.blocs[to].treasury -= pb;
            s.built
                .push((*a.min(b), *a.max(b), (1 << from) | (1 << to)));
            for (x, y) in [(ai, bi), (bi, ai)] {
                s.regions[x].infrastructure =
                    (s.regions[x].infrastructure + Fx::ratio(1, 4)).min(Fx::int(5));
                let gain =
                    s.regions[y].output / (s.regions[x].access + s.regions[y].output).max(Fx(1));
                let r = &mut s.regions[x];
                r.output += r.output * t.access_gain * gain;
            }
            // Built at once and can't be broken: it counts as kept.
            s.blocs[from].record.kept += 1;
            s.blocs[to].record.kept += 1;
        }
        Offer::FundCoalition { seasons } => {
            add_pact(s, PactKind::Coalition, from, to, now + seasons, Fx::ZERO);
        }
        Offer::BorderTruce { seasons } => {
            add_pact(s, PactKind::Truce, from, to, now + seasons, Fx::ZERO);
        }
        Offer::AidTransfer { share, after_shock } => {
            if *after_shock {
                add_pact(s, PactKind::PendingAid, from, to, u32::MAX, *share);
            } else {
                pay(s, from, to, s.blocs[from].treasury * *share, ev);
            }
        }
        Offer::Alliance { against } => {
            let x = *against as usize;
            if !s.at_war(from, x) || !s.blocs[x].alive {
                return false;
            }
            add_pact(s, PactKind::Alliance, from, to, u32::MAX, Fx::ZERO);
            declare(s, to, x);
        }
        Offer::Ceasefire { seasons } => {
            if !s.at_war(from, to) {
                return false;
            }
            end_war(s, from, to);
            add_pact(s, PactKind::Ceasefire, from, to, now + seasons, Fx::ZERO);
        }
        Offer::Peace { cede } => {
            if !s.at_war(from, to) {
                return false;
            }
            end_war(s, from, to);
            if let Some(c) = cede {
                let c = *c as usize;
                let owner = s.regions[c].owner as usize;
                let other = if owner == from {
                    to
                } else if owner == to {
                    from
                } else {
                    return true;
                };
                // Forces there go home first.
                let home = s.blocs[owner].capital as usize;
                let f = std::mem::take(&mut s.regions[c].forces);
                s.regions[home].forces += f;
                military::conquer(map, t, s, c, other, None);
                s.regions[c].unrest = 0;
                ev.push(SeasonEvent::Ceded {
                    region: c as u16,
                    from: owner as u8,
                    to: other as u8,
                });
            }
        }
        Offer::Tribute {
            proposer_pays,
            share,
            seasons,
        } => {
            let (payer, payee) = if *proposer_pays {
                (from, to)
            } else {
                (to, from)
            };
            add_pact(s, PactKind::Tribute, payer, payee, now + seasons, *share);
        }
    }
    true
}

fn pay(s: &mut State, from: usize, to: usize, amount: Fx, ev: &mut Vec<SeasonEvent>) {
    let amount = amount.min(s.blocs[from].treasury).max(Fx::ZERO);
    s.blocs[from].treasury -= amount;
    s.blocs[to].treasury += amount;
    if amount.is_pos() {
        ev.push(SeasonEvent::Payment {
            from: from as u8,
            to: to as u8,
            amount,
        });
    }
}

/// Put two blocs at war. Breaking a ceasefire to do so goes on the record.
pub fn declare(s: &mut State, a: usize, b: usize) {
    if a == b || s.at_war(a, b) {
        return;
    }
    let before = s.pacts.len();
    s.pacts.retain(|p| {
        !(p.kind == PactKind::Ceasefire
            && ((p.a as usize, p.b as usize) == (a, b) || (p.a as usize, p.b as usize) == (b, a)))
    });
    if s.pacts.len() != before {
        s.blocs[a].record.broken += 1;
    }
    s.blocs[a].at_war |= 1 << b;
    s.blocs[b].at_war |= 1 << a;
}

fn end_war(s: &mut State, a: usize, b: usize) {
    s.blocs[a].at_war &= !(1 << b);
    s.blocs[b].at_war &= !(1 << a);
}

/// A bloc walks away from a pact early: it's removed and counts as broken.
pub fn leave(s: &mut State, bloc: usize, id: u32) -> bool {
    let Some(i) = s
        .pacts
        .iter()
        .position(|p| p.id == id && (p.a as usize == bloc || p.b as usize == bloc))
    else {
        return false;
    };
    s.pacts.remove(i);
    s.blocs[bloc].record.broken += 1;
    true
}

/// Start of a season: pay tribute.
pub fn tribute(s: &mut State, t: &Tuning, ev: &mut Vec<SeasonEvent>) {
    for i in 0..s.pacts.len() {
        let p = s.pacts[i].clone();
        if p.kind == PactKind::Tribute {
            let income = t.tax * s.bloc_output(p.a as usize);
            pay(s, p.a as usize, p.b as usize, income * p.share, ev);
        }
    }
}

/// After shocks: pending aid pays out to a bloc that was hit.
pub fn aid_after_shocks(s: &mut State, ev: &mut Vec<SeasonEvent>) {
    let mut i = 0;
    while i < s.pacts.len() {
        let p = s.pacts[i].clone();
        let hit = s.regions.iter().any(|r| r.owner == p.b && r.loss.is_pos());
        if p.kind == PactKind::PendingAid && hit {
            pay(
                s,
                p.a as usize,
                p.b as usize,
                s.blocs[p.a as usize].treasury * p.share,
                ev,
            );
            s.pacts.remove(i);
            s.blocs[p.a as usize].record.kept += 1;
        } else {
            i += 1;
        }
    }
}

/// End of a season: pacts that reach their term count as kept; pacts with a dead party lapse.
pub fn expire(s: &mut State) {
    let season = s.season;
    let alive: Vec<bool> = s.blocs.iter().map(|b| b.alive).collect();
    let mut kept = vec![0u16; s.blocs.len()];
    s.pacts.retain(|p| {
        if !alive[p.a as usize] || !alive[p.b as usize] {
            return false;
        }
        if p.until <= season {
            kept[p.a as usize] += 1;
            kept[p.b as usize] += 1;
            return false;
        }
        true
    });
    for (b, k) in kept.into_iter().enumerate() {
        s.blocs[b].record.kept += k;
    }
}

/// Hash pacts and pending offers into the state hash.
pub fn hash_into(s: &State, h: &mut StateHasher) {
    h.u64(s.next_id as u64);
    h.u64(s.pacts.len() as u64);
    for p in &s.pacts {
        h.u64((p.id as u64) << 32 | (p.kind as u64) << 16 | (p.a as u64) << 8 | p.b as u64);
        h.u64(p.until as u64);
        h.fx(p.share);
    }
    h.u64(s.pending.len() as u64);
    for p in &s.pending {
        h.u64((p.id as u64) << 16 | (p.from as u64) << 8 | p.to as u64);
        h.bytes(
            serde_json::to_string(&p.offer)
                .unwrap_or_default()
                .as_bytes(),
        );
    }
}
