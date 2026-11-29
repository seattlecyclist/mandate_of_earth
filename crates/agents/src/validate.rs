//! Checks model output against the schema and the rules of the moment.
//!
//! Validation never fails outright: a malformed reply must never stall the
//! table (spec §12). Whatever is legal is kept, everything else is dropped and
//! reported as an [`Issue`]. If the policy itself can't be used, the result
//! has `policy: None` and the seat keeps its previous policy. A respond call
//! always yields exactly one answer per incoming offer; anything missing or
//! unreadable declines.
//!
//! The output is fixed-point (permille), so the same reply always gives the
//! same engine input on every platform.

use std::collections::BTreeSet;
use std::fmt;

use mandate_types::{SeatId, TerritoryId};
use serde_json::Value;

use crate::fence::clean;
use crate::moment::*;

/// Most raw offers looked at; the rest are ignored unread.
const MAX_RAW_OFFERS: usize = 8;
/// Largest raw weight accepted before normalising.
const MAX_RAW_WEIGHT: f64 = 1.0e6;

/// Something in a reply that was dropped, clamped or ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Where, such as `offers[1].split`.
    pub path: String,
    /// What was wrong.
    pub problem: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.problem)
    }
}

#[derive(Default)]
struct Issues(Vec<Issue>);

impl Issues {
    fn add(&mut self, path: impl Into<String>, problem: impl Into<String>) {
        self.0.push(Issue {
            path: path.into(),
            problem: problem.into(),
        });
    }
}

/// Find the JSON object in a model reply, tolerating code fences or a line of
/// prose around it.
pub fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (end > start).then(|| &text[start..=end])
}

fn parse_object(text: &str, issues: &mut Issues) -> Option<serde_json::Map<String, Value>> {
    let Some(json) = extract_json(text) else {
        issues.add("$", "no JSON object found");
        return None;
    };
    match serde_json::from_str::<Value>(json) {
        Ok(Value::Object(map)) => Some(map),
        Ok(_) => {
            issues.add("$", "not a JSON object");
            None
        }
        Err(e) => {
            issues.add("$", format!("invalid JSON: {e}"));
            None
        }
    }
}

/// Validate a propose reply. Returns the usable parts and what was dropped.
pub fn validate_propose(text: &str, ctx: &MomentContext) -> (ValidPropose, Vec<Issue>) {
    let mut issues = Issues::default();
    let mut out = ValidPropose {
        policy: None,
        offers: vec![],
        statement: String::new(),
        reason: String::new(),
    };
    let Some(mut map) = parse_object(text, &mut issues) else {
        return (out, issues.0);
    };

    match map.remove("policy") {
        None => issues.add("policy", "missing; previous policy kept"),
        Some(v) => match serde_json::from_value::<Policy>(v) {
            Ok(p) => out.policy = validate_policy(&p, ctx, &mut issues),
            Err(e) => issues.add("policy", format!("{e}; previous policy kept")),
        },
    }

    let declared: BTreeSet<SeatId> = out
        .policy
        .as_ref()
        .map(|p| p.war.declare_war_on.iter().cloned().collect())
        .unwrap_or_default();

    match map.remove("offers") {
        None | Some(Value::Null) => {}
        Some(Value::Array(raw)) => {
            if raw.len() > MAX_RAW_OFFERS {
                issues.add("offers", format!("only the first {MAX_RAW_OFFERS} read"));
            }
            for (i, v) in raw.into_iter().take(MAX_RAW_OFFERS).enumerate() {
                let path = format!("offers[{i}]");
                if out.offers.len() == MAX_OFFERS {
                    issues.add(path, format!("more than {MAX_OFFERS} offers"));
                    continue;
                }
                match serde_json::from_value::<OfferOut>(v) {
                    Ok(o) => {
                        if let Some(ok) = validate_offer(&o, ctx, &declared, &path, &mut issues) {
                            out.offers.push(ok);
                        }
                    }
                    Err(e) => issues.add(path, e.to_string()),
                }
            }
        }
        Some(_) => issues.add("offers", "not a list"),
    }

    out.statement = take_text(&mut map, "statement", MAX_STATEMENT_CHARS, &mut issues);
    out.reason = take_text(&mut map, "reason", MAX_REASON_CHARS, &mut issues);

    for key in map.keys() {
        issues.add(key.clone(), "unknown field ignored");
    }
    (out, issues.0)
}

fn take_text(
    map: &mut serde_json::Map<String, Value>,
    key: &str,
    max: usize,
    issues: &mut Issues,
) -> String {
    match map.remove(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            let c = clean(&s, max);
            if c.chars().count() < s.trim().chars().count() {
                issues.add(key, format!("cleaned or cut to {max} characters"));
            }
            c
        }
        Some(_) => {
            issues.add(key, "not a string");
            String::new()
        }
    }
}

/// Validate a respond reply: exactly one answer per offer in
/// `ctx.offers_to_me`, in that order. Missing or unreadable answers decline.
pub fn validate_respond(text: &str, ctx: &MomentContext) -> (ValidRespond, Vec<Issue>) {
    let mut issues = Issues::default();
    let given: Vec<Answer> = match parse_object(text, &mut issues) {
        None => vec![],
        Some(map) => match serde_json::from_value::<RespondOutput>(Value::Object(map)) {
            Ok(r) => r.answers,
            Err(e) => {
                issues.add("$", e.to_string());
                vec![]
            }
        },
    };
    let known: BTreeSet<&str> = ctx.offers_to_me.iter().map(|o| o.id.as_str()).collect();
    for (i, a) in given.iter().enumerate() {
        if !known.contains(a.offer_id.as_str()) {
            issues.add(format!("answers[{i}]"), "unknown offer id ignored");
        }
    }
    let answers = ctx
        .offers_to_me
        .iter()
        .map(|o| match given.iter().find(|a| a.offer_id == o.id) {
            Some(a) => Answer {
                offer_id: o.id.clone(),
                accept: a.accept,
                reply: clean(&a.reply, MAX_REPLY_CHARS),
            },
            None => {
                issues.add(format!("answers[{}]", o.id), "no answer; declined");
                Answer {
                    offer_id: o.id.clone(),
                    accept: false,
                    reply: String::new(),
                }
            }
        })
        .collect();
    (ValidRespond { answers }, issues.0)
}

/// Normalise weights to permille summing to exactly 1000 (largest remainder,
/// ties to the earlier field). `None` if any weight is negative, not finite,
/// too large, or all are zero.
pub fn normalise_weights(w: &Weights) -> Option<ValidWeights> {
    let raw = [w.invest, w.link, w.fortify, w.found, w.care, w.military];
    if raw
        .iter()
        .any(|x| !x.is_finite() || *x < 0.0 || *x > MAX_RAW_WEIGHT)
    {
        return None;
    }
    // Micro-units as integers; everything after this line is integer maths.
    let units: [u64; 6] = raw.map(|x| (x * 1.0e6).round() as u64);
    let total: u64 = units.iter().sum();
    if total == 0 {
        return None;
    }
    let mut per = [0u16; 6];
    let mut rem = [(0u64, 0usize); 6];
    for i in 0..6 {
        per[i] = (units[i] * 1000 / total) as u16;
        rem[i] = (units[i] * 1000 % total, i);
    }
    let short = 1000 - per.iter().map(|&p| u64::from(p)).sum::<u64>();
    rem.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for &(_, i) in rem.iter().take(short as usize) {
        per[i] += 1;
    }
    Some(ValidWeights {
        invest: per[0],
        link: per[1],
        fortify: per[2],
        found: per[3],
        care: per[4],
        military: per[5],
    })
}

fn permille(x: f64) -> Option<u16> {
    (x.is_finite() && (0.0..=1.0).contains(&x)).then(|| (x * 1000.0).round() as u16)
}

/// Keep items that pass `ok`, dropping duplicates and anything past `max`.
fn filter_list<T: Clone + Ord + fmt::Debug>(
    items: &[T],
    max: usize,
    path: &str,
    issues: &mut Issues,
    mut ok: impl FnMut(&T) -> Result<(), &'static str>,
) -> Vec<T> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if let Err(why) = ok(it) {
            issues.add(format!("{path}[{i}]"), format!("{it:?} dropped: {why}"));
        } else if !seen.insert(it.clone()) {
            issues.add(format!("{path}[{i}]"), "duplicate dropped");
        } else if out.len() == max {
            issues.add(format!("{path}[{i}]"), format!("more than {max}; dropped"));
        } else {
            out.push(it.clone());
        }
    }
    out
}

fn validate_policy(p: &Policy, ctx: &MomentContext, issues: &mut Issues) -> Option<ValidPolicy> {
    let Some(weights) = normalise_weights(&p.weights) else {
        issues.add(
            "policy.weights",
            "must be non-negative numbers, not all zero; previous policy kept",
        );
        return None;
    };
    let known = |set: &BTreeSet<String>| {
        let set = set.clone();
        move |s: &String| {
            if set.contains(s) {
                Ok(())
            } else {
                Err("unknown")
            }
        }
    };
    let sector_focus = filter_list(
        &p.sector_focus,
        MAX_SECTORS,
        "policy.sector_focus",
        issues,
        known(&ctx.sectors),
    );
    let fortify_hazards = filter_list(
        &p.fortify_hazards,
        MAX_HAZARDS,
        "policy.fortify_hazards",
        issues,
        known(&ctx.hazards),
    );
    let targets = filter_list(&p.targets, MAX_TARGETS, "policy.targets", issues, |r| {
        if ctx.regions.contains_key(r) {
            Ok(())
        } else {
            Err("unknown region")
        }
    });

    let reserve = if p.reserve.is_finite() {
        p.reserve.clamp(0.0, MAX_RESERVE)
    } else {
        0.0
    };
    if reserve != p.reserve {
        issues.add("policy.reserve", format!("clamped to {reserve}"));
    }
    let reserve_permille = permille(reserve).unwrap_or(0);

    let fund_bid = match &p.fund_bid {
        None => None,
        Some(FundBid {
            style: BidStyle::None,
            ..
        }) => None,
        Some(b) => match &b.project {
            Some(pr) if ctx.project_types.contains(pr) => Some(b.clone()),
            other => {
                issues.add(
                    "policy.fund_bid.project",
                    format!("{other:?} unknown; not bidding"),
                );
                None
            }
        },
    };

    let war = validate_war(&p.war, ctx, issues);
    Some(ValidPolicy {
        weights,
        sector_focus,
        targets,
        fortify_hazards,
        reserve_permille,
        fund_bid,
        war,
    })
}

fn validate_war(w: &WarPlan, ctx: &MomentContext, issues: &mut Issues) -> WarPlan {
    let declare_war_on = filter_list(
        &w.declare_war_on,
        MAX_WAR_ENTRIES,
        "policy.war.declare_war_on",
        issues,
        |s| {
            if !ctx.rivals.contains(s) {
                Err("not a rival")
            } else if ctx.at_war_with.contains(s) {
                Err("already at war")
            } else {
                Ok(())
            }
        },
    );
    let enemies: BTreeSet<&SeatId> = ctx.at_war_with.iter().chain(&declare_war_on).collect();
    let held = |path: &str, list: &[TerritoryId], issues: &mut Issues| {
        filter_list(list, MAX_WAR_ENTRIES, path, issues, |r| {
            if ctx.holds(r) {
                Ok(())
            } else {
                Err("not held by you")
            }
        })
    };
    let raise = held("policy.war.raise", &w.raise, issues);
    let hold = held("policy.war.hold", &w.hold, issues);
    // Waypoints first: a bad one is dropped on its own and the push keeps the rest.
    let pushes: Vec<Push> = w
        .push
        .iter()
        .enumerate()
        .map(|(i, p)| Push {
            via: filter_list(
                &p.via,
                MAX_PUSH_VIA,
                &format!("policy.war.push[{i}].via"),
                issues,
                |r| match ctx.regions.get(r) {
                    None => Err("unknown region"),
                    Some(Some(h)) if h != &ctx.me && !enemies.contains(h) => {
                        Err("held by a seat you are not at war with")
                    }
                    _ => Ok(()),
                },
            ),
            ..p.clone()
        })
        .collect();
    let push = filter_list(&pushes, MAX_WAR_ENTRIES, "policy.war.push", issues, |p| {
        if !ctx.holds(&p.from) {
            return Err("`from` not held by you");
        }
        match ctx.regions.get(&p.to) {
            None => Err("unknown `to` region"),
            Some(Some(h)) if h == &ctx.me => Err("`to` is already yours"),
            Some(Some(h)) if !enemies.contains(h) => {
                Err("`to` is held by a seat you are not at war with")
            }
            _ => Ok(()),
        }
    });
    let embargo = filter_list(
        &w.embargo,
        MAX_WAR_ENTRIES,
        "policy.war.embargo",
        issues,
        |s| {
            if !ctx.rivals.contains(s) {
                Err("not a rival")
            } else if ctx.embargoing.contains(s) {
                Err("already embargoed")
            } else {
                Ok(())
            }
        },
    );
    let lift_embargo = filter_list(
        &w.lift_embargo,
        MAX_WAR_ENTRIES,
        "policy.war.lift_embargo",
        issues,
        |s| {
            if ctx.embargoing.contains(s) {
                Ok(())
            } else {
                Err("not embargoed by you")
            }
        },
    );
    let lobby = filter_list(&w.lobby, MAX_WAR_ENTRIES, "policy.war.lobby", issues, |s| {
        if ctx.rivals.contains(s) {
            Ok(())
        } else {
            Err("not a rival")
        }
    });
    WarPlan {
        lobby,
        declare_war_on,
        raise,
        push,
        hold,
        embargo,
        lift_embargo,
    }
}

fn validate_offer(
    o: &OfferOut,
    ctx: &MomentContext,
    declared: &BTreeSet<SeatId>,
    path: &str,
    issues: &mut Issues,
) -> Option<ValidOfferOut> {
    let mut bad = |why: String| {
        issues.add(path, why);
        None
    };
    if !ctx.rivals.contains(&o.to) {
        return bad(format!("`to` {:?} is not a rival", o.to.0));
    }
    if declared.contains(&o.to) && !matches!(o.terms, OfferTerms::Tribute { .. }) {
        return bad("can't offer terms to a seat you are declaring war on".into());
    }
    let at_war = ctx.at_war_with.contains(&o.to);
    let seasons_ok = |s: u32, lo: u32| (lo..=10).contains(&s);
    let share_ok = |x: f64| permille(x).filter(|p| (1..=100).contains(p));
    let terms = match &o.terms {
        OfferTerms::CorridorPact { a, b, split } => {
            if !ctx.holds(a) {
                return bad("corridor `a` must be your region".into());
            }
            if ctx.holder(b) != Some(&o.to) {
                return bad("corridor `b` must be the recipient's region".into());
            }
            match permille(*split).filter(|p| (300..=700).contains(p)) {
                Some(split_permille) => ValidOffer::CorridorPact {
                    a: a.clone(),
                    b: b.clone(),
                    split_permille,
                },
                None => return bad("split must be 0.3 to 0.7".into()),
            }
        }
        OfferTerms::FundCoalition { project, seasons } => {
            if !ctx.project_types.contains(project) {
                return bad(format!("unknown project type {project:?}"));
            }
            if !seasons_ok(*seasons, 2) {
                return bad("coalition seasons must be 2 to 10".into());
            }
            ValidOffer::FundCoalition {
                project: project.clone(),
                seasons: *seasons,
            }
        }
        OfferTerms::BorderTruce { seasons } => {
            if !seasons_ok(*seasons, 1) {
                return bad("truce seasons must be 1 to 10".into());
            }
            ValidOffer::BorderTruce { seasons: *seasons }
        }
        OfferTerms::AidTransfer { share, when } => match share_ok(*share) {
            Some(share_permille) => ValidOffer::AidTransfer {
                share_permille,
                when: *when,
            },
            None => return bad("aid share must be above 0 and at most 0.1".into()),
        },
        OfferTerms::Alliance { against } => {
            if against == &o.to || !ctx.rivals.contains(against) {
                return bad("alliance `against` must be a third rival".into());
            }
            ValidOffer::Alliance {
                against: against.clone(),
            }
        }
        OfferTerms::Ceasefire { seasons } => {
            if !at_war {
                return bad("ceasefire needs a war with the recipient".into());
            }
            if !seasons_ok(*seasons, 1) {
                return bad("ceasefire seasons must be 1 to 10".into());
            }
            ValidOffer::Ceasefire { seasons: *seasons }
        }
        OfferTerms::Peace { cede, demand } => {
            if !at_war {
                return bad("peace needs a war with the recipient".into());
            }
            if cede.is_some() && demand.is_some() {
                return bad("peace trades at most one region".into());
            }
            if cede.as_ref().is_some_and(|r| !ctx.holds(r)) {
                return bad("`cede` must be your region".into());
            }
            if demand
                .as_ref()
                .is_some_and(|r| ctx.holder(r) != Some(&o.to))
            {
                return bad("`demand` must be the recipient's region".into());
            }
            ValidOffer::Peace {
                cede: cede.clone(),
                demand: demand.clone(),
            }
        }
        OfferTerms::Tribute {
            share,
            seasons,
            direction,
        } => {
            if !seasons_ok(*seasons, 1) {
                return bad("tribute seasons must be 1 to 10".into());
            }
            match share_ok(*share) {
                Some(share_permille) => ValidOffer::Tribute {
                    share_permille,
                    seasons: *seasons,
                    direction: *direction,
                },
                None => return bad("tribute share must be above 0 and at most 0.1".into()),
            }
        }
        OfferTerms::DefensePact { seasons } => {
            if !seasons_ok(*seasons, 2) {
                return bad("defense pact seasons must be 2 to 10".into());
            }
            ValidOffer::DefensePact { seasons: *seasons }
        }
        OfferTerms::PeaceTreaty {
            cede,
            demand,
            reparations,
            seasons,
            direction,
        } => {
            if !at_war {
                return bad("peace treaty needs a war with the recipient".into());
            }
            if cede.len() > 3 || demand.len() > 3 {
                return bad("a treaty trades at most 3 regions each way".into());
            }
            if cede.iter().any(|r| !ctx.holds(r)) {
                return bad("every `cede` region must be yours".into());
            }
            if demand.iter().any(|r| ctx.holder(r) != Some(&o.to)) {
                return bad("every `demand` region must be the recipient's".into());
            }
            let mine = ctx.regions.values().filter(|h| h.as_ref() == Some(&ctx.me));
            if cede.len() >= mine.count() {
                return bad("you can't cede your last region".into());
            }
            let Some(reparations_permille) = permille(*reparations).filter(|p| *p <= 100) else {
                return bad("reparations must be 0 to 0.1".into());
            };
            if reparations_permille > 0 && !seasons_ok(*seasons, 1) {
                return bad("reparation seasons must be 1 to 10".into());
            }
            let dedup = |v: &[TerritoryId]| {
                let mut out: Vec<TerritoryId> = vec![];
                for r in v {
                    if !out.contains(r) {
                        out.push(r.clone());
                    }
                }
                out
            };
            ValidOffer::PeaceTreaty {
                cede: dedup(cede),
                demand: dedup(demand),
                reparations_permille,
                seasons: if reparations_permille > 0 {
                    *seasons
                } else {
                    0
                },
                direction: *direction,
            }
        }
        OfferTerms::Embargo { against } => {
            if against == &o.to || !ctx.rivals.contains(against) {
                return bad("embargo `against` must be a third rival".into());
            }
            ValidOffer::Embargo {
                against: against.clone(),
            }
        }
    };
    Some(ValidOfferOut {
        to: o.to.clone(),
        terms,
    })
}
