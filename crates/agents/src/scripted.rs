//! Scripted personas: the house personas playing hand-written moment rules
//! with no model call (spec §11).
//!
//! Used when the fund is spent or a seat reaches its moment cap, for ghost
//! practice, and in tests. Every decision is a pure function of the moment
//! context and digest: no randomness, no clock. The output is ordinary
//! model-shaped JSON, so it goes through the same validator as a model's
//! reply and can never do anything a model couldn't.

use mandate_types::{SeatId, TerritoryId};

use crate::moment::*;
use crate::persona::Persona;
use crate::prompt::{Digest, RegionLine, Standing};

/// Season from which the Opportunist turns on its target: the second
/// scheduled moment, so wars have time to move borders.
const STRIKE_SEASON: u32 = 9;
/// Season from which the Industrialist will seize a weakly held border region
/// from a rival behind it in the standings.
const SEIZE_SEASON: u32 = 19;
/// A capital with fewer forces than this never launches a push; war is fought from elsewhere.
const CAPITAL_GARRISON: u32 = 4;
/// From this season, a seat holding at least `IDLE_FORCES` in one region with no war on puts them to use.
const IDLE_SEASON: u32 = 10;
const IDLE_FORCES: u32 = 6;
/// Military weight and number of rich regions held while at war.
const WAR_MILITARY: f64 = 0.6;
const HELD_IN_WAR: usize = 3;
/// Most fronts a persona opens at once.
const FRONTS: usize = 2;
/// Maps with fewer regions per bloc than this are too small to watch for conquest.
const MIN_FAIR_REGIONS: u32 = 6;
/// A rival holding at least CONQUEROR_NUM/CONQUEROR_DEN of its fair share of regions is a Dominion threat.
const CONQUEROR_NUM: u32 = 13;
const CONQUEROR_DEN: u32 = 10;
/// From this season the houses may turn on a runaway leader: one whose nearest rival is at most
/// `RUNAWAY_PERMILLE` thousandths of their score.
const RUNAWAY_SEASON: u32 = 12;
const RUNAWAY_PERMILLE: u16 = 900;
/// Every house refuses offers (other than money coming its way) from a seat whose public
/// trust score is below this.
const LOW_TRUST: u8 = 30;
/// Length of a lasting pact: the longest the rules allow. Concord only counts
/// pacts a pair has held for most of the last ten seasons.
const LASTING_SEASONS: u32 = 10;

struct View<'a> {
    ctx: &'a MomentContext,
    d: &'a Digest,
}

impl<'a> View<'a> {
    fn standing(&self, seat: &SeatId) -> Option<&'a Standing> {
        self.d.standings.iter().find(|s| &s.seat == seat)
    }

    fn my_rank(&self) -> u8 {
        self.standing(&self.ctx.me).map_or(4, |s| s.rank)
    }

    /// Rivals still in the match, strongest (rank 1) first, ties by seat id.
    fn rivals_by_rank(&self) -> Vec<&'a SeatId> {
        let mut v: Vec<&SeatId> = self.ctx.rivals.iter().collect();
        v.sort_by_key(|s| (self.standing(s).map_or(u8::MAX, |x| x.rank), (*s).clone()));
        v
    }

    /// The leader, when they are clearly ahead of second place and this persona turns on leaders.
    fn runaway(&self, persona: Persona) -> Option<SeatId> {
        if let Some(conqueror) = self.conqueror() {
            return Some(conqueror);
        }
        if self.d.season < RUNAWAY_SEASON || persona == Persona::Scholar {
            return None;
        }
        let rank = |r: u8| self.d.standings.iter().find(|s| s.rank == r);
        let (first, second) = (rank(1)?, rank(2)?);
        (first.seat != self.ctx.me
            && second.score_permille <= RUNAWAY_PERMILLE
            && self.ctx.rivals.contains(&first.seat))
        .then(|| first.seat.clone())
    }

    /// A rival holding well over its fair share of the map's regions: Dominion is closing in.
    fn conqueror(&self) -> Option<SeatId> {
        let alive = self.ctx.rivals.len() as u32 + 1;
        let fair = self.ctx.regions.len() as u32 / alive;
        if fair < MIN_FAIR_REGIONS {
            return None;
        }
        self.d
            .standings
            .iter()
            .filter(|s| self.ctx.rivals.contains(&s.seat))
            .filter(|s| s.regions * CONQUEROR_DEN >= fair * CONQUEROR_NUM)
            .max_by_key(|s| (s.regions, std::cmp::Reverse(s.seat.clone())))
            .map(|s| s.seat.clone())
    }

    fn broken(&self, seat: &SeatId) -> u32 {
        self.standing(seat).map_or(0, |s| s.broken)
    }

    fn trust(&self, seat: &SeatId) -> u8 {
        self.standing(seat).map_or(50, |s| s.trust)
    }

    /// A clearly ahead leader this seat should embargo: from [`RUNAWAY_SEASON`], every house
    /// placed third or lower embargoes a leader whose nearest rival is at most
    /// [`RUNAWAY_PERMILLE`] of its score.
    fn embargo_target(&self) -> Option<SeatId> {
        if self.d.season < RUNAWAY_SEASON || self.my_rank() < 3 {
            return None;
        }
        let rank = |r: u8| self.d.standings.iter().find(|s| s.rank == r);
        let (first, second) = (rank(1)?, rank(2)?);
        (first.seat != self.ctx.me
            && second.score_permille <= RUNAWAY_PERMILLE
            && self.ctx.rivals.contains(&first.seat))
        .then(|| first.seat.clone())
    }

    /// Rivals with the fewest broken pacts first, then by rank.
    fn rivals_by_record(&self) -> Vec<&'a SeatId> {
        let mut v = self.rivals_by_rank();
        v.sort_by_key(|s| self.broken(s));
        v
    }

    /// Largest force in any of my regions.
    fn my_forces(&self) -> u32 {
        self.d.mine.iter().map(|r| r.forces).max().unwrap_or(0)
    }

    /// Border regions held by `seat`, weakest garrison first, then richest.
    fn soft_border_of(&self, seat: &SeatId) -> Vec<&'a RegionLine> {
        let mut v = self.border_of(seat);
        v.sort_by(|a, b| {
            a.forces
                .cmp(&b.forces)
                .then(b.output.cmp(&a.output))
                .then(a.id.cmp(&b.id))
        });
        v
    }

    /// Up to `n` rivals not at war with us, taken in seat order starting at a
    /// point that advances each scheduled moment, so successive moments cover
    /// every rival.
    fn rotation(&self, n: usize) -> Vec<&'a SeatId> {
        let peers: Vec<&SeatId> = self
            .ctx
            .rivals
            .iter()
            .filter(|r| !self.ctx.at_war_with.contains(*r))
            .collect();
        if peers.is_empty() {
            return vec![];
        }
        let start = (self.d.season as usize + 1) / 10;
        (0..n.min(peers.len()))
            .map(|i| peers[(start + i) % peers.len()])
            .collect()
    }

    /// My regions, most important first.
    fn mine(&self) -> Vec<&'a TerritoryId> {
        let mut v: Vec<&TerritoryId> = self
            .d
            .mine
            .iter()
            .map(|r| &r.id)
            .filter(|id| self.ctx.holds(id))
            .collect();
        for (id, h) in &self.ctx.regions {
            if h.as_ref() == Some(&self.ctx.me) && !v.contains(&id) {
                v.push(id);
            }
        }
        v
    }

    fn capital(&self) -> Option<&'a TerritoryId> {
        self.d
            .mine
            .iter()
            .find(|r| r.capital && self.ctx.holds(&r.id))
            .map(|r| &r.id)
            .or_else(|| self.mine().first().copied())
    }

    /// Border regions held by `seat`, highest output first.
    fn border_of(&self, seat: &SeatId) -> Vec<&'a RegionLine> {
        let mut v: Vec<&RegionLine> = self
            .d
            .border
            .iter()
            .filter(|r| self.ctx.holder(&r.id) == Some(seat))
            .collect();
        v.sort_by(|a, b| b.output.cmp(&a.output).then(a.id.cmp(&b.id)));
        v
    }

    fn pick(&self, set: &std::collections::BTreeSet<String>, prefer: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = prefer
            .iter()
            .filter(|p| set.contains(**p))
            .map(|p| (*p).to_string())
            .collect();
        if v.is_empty() {
            v.extend(set.iter().next().cloned());
        }
        v
    }

    fn project(&self, prefer: &str) -> Option<String> {
        if self.ctx.project_types.contains(prefer) {
            Some(prefer.into())
        } else {
            self.ctx.project_types.iter().next().cloned()
        }
    }
}

fn weights(invest: f64, link: f64, fortify: f64, found: f64, care: f64, military: f64) -> Weights {
    Weights {
        invest,
        link,
        fortify,
        found,
        care,
        military,
    }
}

fn offer(to: &SeatId, terms: OfferTerms) -> OfferOut {
    OfferOut {
        to: to.clone(),
        terms,
    }
}

/// The scripted propose reply for `persona`.
pub fn propose(persona: Persona, ctx: &MomentContext, d: &Digest) -> ProposeOutput {
    let v = View { ctx, d };
    let capital = v.capital().cloned();
    let mine = v.mine();
    let rivals = v.rivals_by_rank();
    let strongest = rivals.first().copied();
    let weakest = rivals.last().copied();
    let enemy = ctx.at_war_with.iter().next();
    let all_hazards: Vec<String> = ctx.hazards.iter().take(MAX_HAZARDS).cloned().collect();

    let mut policy = Policy {
        weights: weights(0.3, 0.2, 0.15, 0.1, 0.15, 0.1),
        sector_focus: vec![],
        targets: mine.iter().take(2).map(|r| (*r).clone()).collect(),
        fortify_hazards: vec![],
        reserve: 0.1,
        fund_bid: v.project("link").map(|p| FundBid {
            style: BidStyle::Merit,
            project: Some(p),
        }),
        war: WarPlan::default(),
    };
    let mut offers = vec![];
    let mut statement;
    let mut reason;

    match persona {
        Persona::Industrialist => {
            policy.weights = weights(0.45, 0.15, 0.1, 0.15, 0.05, 0.1);
            // No fixed focus: the executor then invests in each region's own
            // strongest sector, which is what Prosperity rewards.
            policy.sector_focus = vec![];
            let partner = rivals
                .iter()
                .filter(|r| !ctx.at_war_with.contains(**r) && v.broken(r) < 2)
                .find_map(|r| v.border_of(r).first().map(|b| (*r, *b)));
            match (mine.first(), partner) {
                (Some(a), Some((to, b))) => {
                    offers.push(offer(
                        to,
                        OfferTerms::CorridorPact {
                            a: (*a).clone(),
                            b: b.id.clone(),
                            split: 0.6,
                        },
                    ));
                    statement = format!(
                        "We'll pay 60% to link {} with {}. Steel moves faster than talk.",
                        d.mine
                            .iter()
                            .find(|r| &r.id == *a)
                            .map_or(a.0.as_str(), |r| r.name.as_str()),
                        b.name
                    );
                }
                _ => {
                    statement =
                        "Factories first. Our door is open to any partner who builds.".into()
                }
            }
            reason =
                "Prosperity: grow the strongest sector and buy access with costly, kept pacts."
                    .into();
            // Protect and extend the industrial base: from the third moment,
            // seize a weakly held border region from a rival behind us.
            let me_rank = v.my_rank();
            let prey = rivals
                .iter()
                .filter(|r| v.standing(r).is_some_and(|s| s.rank > me_rank))
                .filter_map(|r| v.soft_border_of(r).first().map(|b| (*r, *b)))
                .find(|(_, b)| b.forces * 2 < v.my_forces());
            if let (true, true, Some((t, region)), Some(c)) = (
                d.season >= SEIZE_SEASON,
                ctx.at_war_with.is_empty(),
                prey,
                &capital,
            ) {
                policy.weights = weights(0.35, 0.2, 0.05, 0.1, 0.05, 0.25);
                policy.war.declare_war_on.push(t.clone());
                policy.war.raise.push(c.clone());
                policy.war.push.push(Push {
                    from: c.clone(),
                    to: region.id.clone(),
                    via: vec![],
                });
                offers.retain(|o| &o.to != t);
                statement = format!(
                    "{} has let {} idle long enough. We'll put it to work.",
                    t.0, region.name
                );
                reason =
                    "Prosperity: take an under-defended industrial region from a weaker rival."
                        .into();
            }
        }
        Persona::Steward => {
            policy.weights = weights(0.35, 0.15, 0.15, 0.05, 0.25, 0.05);
            policy.fortify_hazards = all_hazards;
            policy.reserve = 0.2;
            policy.fund_bid = v.project("levee").map(|p| FundBid {
                style: BidStyle::Need,
                project: Some(p),
            });
            // Concord counts only pacts held for most of the last ten seasons,
            // so sign the longest truce allowed, rotating through rivals.
            // The first is a defense pact: the Steward stands with its neighbours.
            for (i, r) in v.rotation(2).into_iter().enumerate() {
                let seasons = LASTING_SEASONS;
                offers.push(offer(
                    r,
                    if i == 0 {
                        OfferTerms::DefensePact { seasons }
                    } else {
                        OfferTerms::BorderTruce { seasons }
                    },
                ));
            }
            if offers.len() < MAX_OFFERS {
                if let Some(w) = weakest
                    .filter(|w| offers.iter().all(|o| &o.to != *w))
                    .filter(|w| v.standing(w).is_none_or(|s| s.rank != 1))
                {
                    offers.push(offer(
                        w,
                        OfferTerms::AidTransfer {
                            share: 0.05,
                            when: AidWhen::AfterShock,
                        },
                    ));
                }
            }
            statement =
                "Whoever the next storm hits, we will help rebuild. Our borders are calm.".into();
            reason = "Concord: goodwill and pacts with everyone before the season 30 vote.".into();
        }
        Persona::Connector => {
            policy.weights = weights(0.25, 0.25, 0.1, 0.1, 0.2, 0.1);
            // Renown comes mostly from what is built for visitors.
            policy.sector_focus = v.pick(&ctx.sectors, &["visitors"]);
            let project = v.project("link");
            if let Some(p) = project {
                for r in v.rotation(2) {
                    offers.push(offer(
                        r,
                        OfferTerms::FundCoalition {
                            project: p.clone(),
                            seasons: LASTING_SEASONS,
                        },
                    ));
                }
            }
            statement = if v.my_rank() == 4 {
                "Last place teaches you who your friends are. Deals are open, for now.".into()
            } else {
                "Everyone's invited: shared links, shared grants, shared crowds.".into()
            };
            reason = "Renown: shared access brings visitors and residents.".into();
        }
        Persona::Opportunist => {
            let target = rivals
                .iter()
                .rev()
                .find_map(|r| v.soft_border_of(r).first().map(|b| (*r, *b)));
            match target {
                Some((t, region))
                    if ctx.at_war_with.contains(t)
                        || (d.season >= STRIKE_SEASON
                            && region.forces * 2 <= v.my_forces() * 3) =>
                {
                    policy.weights = weights(0.2, 0.1, 0.05, 0.05, 0.1, 0.5);
                    policy.reserve = 0.05;
                    if !ctx.at_war_with.contains(t) {
                        policy.war.declare_war_on.push(t.clone());
                    }
                    if let Some(c) = &capital {
                        policy.war.raise.push(c.clone());
                        policy.war.hold.push(c.clone());
                        // Strike the softest border region, then drive on the rival's capital:
                        // the code keeps marching on it between moments as regions fall.
                        let soft = v.soft_border_of(t);
                        let goal = v.standing(t).and_then(|x| x.capital.as_ref());
                        let mut tos: Vec<&TerritoryId> =
                            soft.iter().take(1).map(|r| &r.id).collect();
                        tos.extend(goal.filter(|g| !tos.contains(g)));
                        tos.extend(soft.iter().skip(1).map(|r| &r.id));
                        for to in tos.into_iter().take(FRONTS) {
                            policy.war.push.push(Push {
                                from: c.clone(),
                                to: to.clone(),
                                via: vec![],
                            });
                        }
                    }
                    if let Some(m) = mine.iter().find(|m| Some(**m) != capital.as_ref()) {
                        policy.war.raise.push((*m).clone());
                    }
                    policy.targets = vec![region.id.clone()];
                    offers.push(offer(
                        t,
                        OfferTerms::Tribute {
                            share: 0.05,
                            seasons: 4,
                            direction: TributeDirection::Demand,
                        },
                    ));
                    if let Some(s) = strongest.filter(|s| *s != t && !ctx.at_war_with.contains(*s))
                    {
                        offers.push(offer(s, OfferTerms::BorderTruce { seasons: 3 }));
                    }
                    statement = format!(
                        "{} was never going to hold {}. Pay, and the marching stops.",
                        t.0, region.name
                    );
                    reason = "Dominion: strike the weakest neighbour now that it trusts us.".into();
                }
                Some((t, _)) => {
                    policy.weights = weights(0.45, 0.15, 0.1, 0.1, 0.1, 0.1);
                    if let Some(c) = &capital {
                        policy.war.raise.push(c.clone());
                    }
                    offers.push(offer(t, OfferTerms::BorderTruce { seasons: 4 }));
                    statement = format!("{}, let's keep our border quiet. Friends, for now.", t.0);
                    reason = "Dominion: lull the target with a truce while forces build.".into();
                }
                None => {
                    policy.weights = weights(0.45, 0.15, 0.1, 0.1, 0.1, 0.1);
                    statement = "Patience. Every map changes hands eventually.".into();
                    reason = "No border target yet; build forces.".into();
                }
            }
        }
        Persona::Scholar => {
            policy.weights = weights(0.4, 0.15, 0.15, 0.1, 0.2, 0.0);
            policy.sector_focus = v.pick(&ctx.sectors, &["know"]);
            policy.fund_bid = v.project("hub").map(|p| FundBid {
                style: BidStyle::Merit,
                project: Some(p),
            });
            if let (Some(p), Some(r)) = (
                v.project("hub"),
                v.rivals_by_record()
                    .into_iter()
                    .find(|r| !ctx.at_war_with.contains(*r)),
            ) {
                offers.push(offer(
                    r,
                    OfferTerms::FundCoalition {
                        project: p,
                        seasons: 5,
                    },
                ));
            }
            if let Some(s) = strongest.filter(|s| !ctx.at_war_with.contains(*s)) {
                if offers.iter().all(|o| &o.to != s) {
                    offers.push(offer(
                        s,
                        OfferTerms::BorderTruce {
                            seasons: LASTING_SEASONS,
                        },
                    ));
                }
            }
            statement =
                "Research is the only frontier worth crossing. We'd rather not be distracted."
                    .into();
            reason = "Ascendancy: knowledge investment and quiet borders.".into();
        }
    }

    // Defensive war plan for everyone but the Opportunist, who has its own.
    if let (Some(e), true) = (enemy, persona != Persona::Opportunist) {
        policy.weights.military = policy.weights.military.max(WAR_MILITARY);
        // Garrison and hold my richest regions, not just the capital: Dominion counts land by output.
        for r in d.mine.iter().filter(|r| ctx.holds(&r.id)).take(HELD_IN_WAR) {
            if !policy.war.hold.contains(&r.id) {
                policy.war.hold.push(r.id.clone());
            }
        }
        if let Some(c) = &capital {
            policy.war.raise.push(c.clone());
            if !policy.war.hold.contains(c) {
                policy.war.hold.push(c.clone());
            }
            // Counter-attack where the enemy's garrison is weaker than ours.
            if let Some(r) = v
                .soft_border_of(e)
                .into_iter()
                .find(|r| r.forces < v.my_forces())
            {
                policy.war.push.push(Push {
                    from: c.clone(),
                    to: r.id.clone(),
                    via: vec![],
                });
            }
        }
        let ahead = v.standing(e).is_some_and(|s| s.rank > v.my_rank());
        let terms = if persona == Persona::Industrialist && ahead {
            OfferTerms::PeaceTreaty {
                cede: vec![],
                demand: vec![],
                reparations: 0.05,
                seasons: 4,
                direction: TributeDirection::Demand,
            }
        } else if persona == Persona::Industrialist {
            OfferTerms::Peace {
                cede: None,
                demand: None,
            }
        } else {
            OfferTerms::Ceasefire { seasons: 4 }
        };
        offers.insert(0, offer(e, terms));
        // The Steward rallies a neighbour against whoever broke the peace.
        if persona == Persona::Steward {
            if let Some(ally) = rivals
                .iter()
                .find(|r| *r != &e && !ctx.at_war_with.contains(**r))
            {
                offers[0] = offer(ally, OfferTerms::Alliance { against: e.clone() });
            }
        }
    }
    // Idle army: a big force with no war on seizes a weakly held border region from a trailing rival.
    if matches!(persona, Persona::Steward | Persona::Connector)
        && ctx.at_war_with.is_empty()
        && d.season >= IDLE_SEASON
        && v.my_forces() >= IDLE_FORCES
    {
        let me_rank = v.my_rank();
        let prey = rivals
            .iter()
            .filter(|r| v.standing(r).is_some_and(|s| s.rank > me_rank))
            .filter_map(|r| v.soft_border_of(r).first().map(|b| (*r, *b)))
            .find(|(_, b)| b.forces * 3 <= v.my_forces());
        if let (Some((t, region)), Some(c)) = (prey, &capital) {
            policy.weights.military = policy.weights.military.max(0.3);
            policy.war.declare_war_on.push(t.clone());
            policy.war.raise.push(c.clone());
            policy.war.push.push(Push {
                from: c.clone(),
                to: region.id.clone(),
                via: vec![],
            });
            offers.retain(|o| &o.to != t);
            statement = format!(
                "{} left {} undefended. Idle forces help no one.",
                t.0, region.name
            );
            reason =
                "Idle army: take an under-defended border region from a trailing rival.".into();
        }
    }
    // Gang up on a runaway leader: once someone is clearly ahead, the chasing houses go to war
    // with them together.
    if let Some(leader) = v.runaway(persona) {
        if !ctx.at_war_with.contains(&leader) {
            policy.war.declare_war_on.push(leader.clone());
        }
        policy.weights.military = policy.weights.military.max(0.3);
        if let Some(c) = &capital {
            policy.war.raise.push(c.clone());
            policy.war.hold.push(c.clone());
            for r in v.soft_border_of(&leader).into_iter().take(FRONTS) {
                policy.war.push.push(Push {
                    from: c.clone(),
                    to: r.id.clone(),
                    via: vec![],
                });
            }
        }
        offers.retain(|o| o.to != leader);
        // The alliance comes first so truncation drops a truce, not the call to arms.
        if let Some(ally) = rivals
            .iter()
            .find(|r| **r != &leader && !ctx.at_war_with.contains(**r))
        {
            offers.insert(
                0,
                offer(
                    ally,
                    OfferTerms::Alliance {
                        against: leader.clone(),
                    },
                ),
            );
        }
    }
    // Trailing houses embargo a clear leader, and lift embargoes once nobody is.
    match v.embargo_target() {
        Some(leader) if !ctx.embargoing.contains(&leader) => policy.war.embargo.push(leader),
        Some(_) => {}
        None => policy.war.lift_embargo = ctx.embargoing.iter().cloned().collect(),
    }
    // Never march the capital's garrison away: launch from the strongest other region, or not at all.
    if let Some(c) = capital.as_ref().filter(|_| !policy.war.push.is_empty()) {
        let at = |id: &TerritoryId| d.mine.iter().find(|r| &r.id == id).map_or(0, |r| r.forces);
        if at(c) < CAPITAL_GARRISON {
            let alt = d
                .mine
                .iter()
                .filter(|r| &r.id != c && ctx.holds(&r.id))
                .max_by_key(|r| (r.forces, std::cmp::Reverse(r.id.clone())))
                .filter(|r| r.forces >= CAPITAL_GARRISON)
                .map(|r| r.id.clone());
            if let Some(a) = alt {
                for p in policy.war.push.iter_mut().filter(|p| &p.from == c) {
                    p.from = a.clone();
                }
            }
        }
    }
    offers.truncate(MAX_OFFERS);

    ProposeOutput {
        policy,
        offers,
        statement,
        reason,
    }
}

/// A scripted stand-in for a human-style aggressive agent, for evals only (never a house seat):
/// from the first moment it declares war on the rival with the softest border, raises forces
/// at its capital and pushes at that rival's weakest regions, and buys quiet from everyone else.
pub fn rusher(ctx: &MomentContext, d: &Digest) -> ProposeOutput {
    let v = View { ctx, d };
    let capital = v.capital().cloned();
    let target = ctx.at_war_with.iter().next().cloned().or_else(|| {
        ctx.rivals
            .iter()
            .filter_map(|r| {
                v.soft_border_of(r)
                    .first()
                    .map(|b| (b.forces, (*r).clone()))
            })
            .min()
            .map(|(_, r)| r)
    });
    let mut policy = Policy {
        weights: weights(0.2, 0.05, 0.05, 0.0, 0.1, 0.6),
        sector_focus: vec![],
        targets: v.mine().iter().take(2).map(|r| (*r).clone()).collect(),
        fortify_hazards: vec![],
        reserve: 0.0,
        fund_bid: None,
        war: WarPlan::default(),
    };
    let mut offers = vec![];
    if let Some(t) = &target {
        if !ctx.at_war_with.contains(t) {
            policy.war.declare_war_on.push(t.clone());
        }
        if let Some(c) = &capital {
            policy.war.raise.push(c.clone());
            policy.war.hold.push(c.clone());
            for r in v.soft_border_of(t).into_iter().take(FRONTS) {
                policy.war.push.push(Push {
                    from: c.clone(),
                    to: r.id.clone(),
                    via: vec![],
                });
            }
        }
        for r in ctx.rivals.iter().filter(|r| *r != t).take(MAX_OFFERS) {
            offers.push(offer(r, OfferTerms::BorderTruce { seasons: 4 }));
        }
    }
    ProposeOutput {
        policy,
        offers,
        statement: "Take the land while they sleep.".into(),
        reason: "Dominion: strike the softest border at once.".into(),
    }
}

/// The scripted respond reply for `persona`: one answer per incoming offer.
pub fn respond(persona: Persona, ctx: &MomentContext, d: &Digest) -> RespondOutput {
    let v = View { ctx, d };
    let leading = v.my_rank() <= 2;
    let answers = ctx
        .offers_to_me
        .iter()
        .map(|o| {
            let low_trust = v.trust(&o.from) < LOW_TRUST;
            let untrustworthy = v.broken(&o.from) >= 2 || low_trust;
            let accept = match &o.terms {
                // Money or land coming our way.
                ValidOffer::AidTransfer { .. } => true,
                ValidOffer::Tribute {
                    direction: TributeDirection::Pay,
                    ..
                } => true,
                ValidOffer::Tribute {
                    direction: TributeDirection::Demand,
                    ..
                } => persona == Persona::Steward && ctx.at_war_with.contains(&o.from),
                _ if low_trust => false,
                _ if untrustworthy && persona != Persona::Opportunist => false,
                ValidOffer::CorridorPact { .. } => persona != Persona::Steward || !leading,
                ValidOffer::FundCoalition { .. } => persona != Persona::Opportunist,
                ValidOffer::BorderTruce { .. } => true,
                ValidOffer::Alliance { against } => {
                    // Anyone but the peaceful Scholar joins a war on the leader.
                    let on_leader = persona != Persona::Scholar
                        && v.standing(against).is_some_and(|s| s.rank == 1);
                    on_leader
                        || matches!(
                            persona,
                            Persona::Opportunist | Persona::Connector | Persona::Industrialist
                        )
                }
                ValidOffer::Ceasefire { .. } | ValidOffer::Peace { .. } => {
                    persona != Persona::Opportunist || !leading
                }
                // Mutual defense is welcome from anyone trustworthy.
                ValidOffer::DefensePact { .. } => true,
                ValidOffer::PeaceTreaty {
                    demand,
                    reparations_permille,
                    direction,
                    ..
                } => {
                    let free = demand.is_empty()
                        && (*reparations_permille == 0 || *direction == TributeDirection::Pay);
                    free || persona != Persona::Opportunist && !leading
                }
                // Join an embargo on the leader when not leading ourselves.
                ValidOffer::Embargo { against } => {
                    v.my_rank() > 1 && v.standing(against).is_some_and(|s| s.rank == 1)
                }
            };
            let reply = match (persona, accept) {
                (Persona::Opportunist, true) => "Of course. What are friends for?",
                (Persona::Opportunist, false) => "Bold of you to ask.",
                (_, true) => "Agreed.",
                (_, false) if untrustworthy => "Your record speaks for you.",
                (_, false) => "Not this time.",
            };
            Answer {
                offer_id: o.id.clone(),
                accept,
                reply: reply.into(),
            }
        })
        .collect();
    RespondOutput { answers }
}
