//! The moment harness against mocks and recorded replies, and the scripted
//! personas across situations. No network, no keys.

use std::cell::Cell;

use mandate_agents::budget::{moment_reserve_micros, ScriptedReason, Tier, MAX_MOMENTS_PER_SEAT};
use mandate_agents::harness::{play_moment, play_scripted, Seat, Source};
use mandate_agents::moment::ValidOffer;
use mandate_agents::persona::Persona;
use mandate_agents::sample::{gulf_context, gulf_digest};
use mandate_agents::scripted;
use mandate_types::mocks::MockHouse;
use mandate_types::services::HouseModel;
use mandate_types::{Error, Result, SeatId};
use serde_json::Value;

const FUND: u64 = 1_000_000;

fn reply(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/replies/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Replays recorded replies, chosen by which call the request is for.
struct Recorded {
    calls: Cell<u32>,
}

impl HouseModel for Recorded {
    fn complete(&self, request: &str) -> Result<(String, u64)> {
        self.calls.set(self.calls.get() + 1);
        let req: Value = serde_json::from_str(request).expect("request is JSON");
        assert!(req["system"].as_str().unwrap().starts_with("Your mandate"));
        match req["call"].as_str().unwrap() {
            "propose" => {
                assert_eq!(req["tool"]["name"], "submit_moment");
                Ok((reply("propose_good.txt"), 350))
            }
            "respond" => Ok((reply("respond_mixed.txt"), 90)),
            other => panic!("unexpected call {other}"),
        }
    }
}

struct Fails(Error);

impl HouseModel for Fails {
    fn complete(&self, _: &str) -> Result<(String, u64)> {
        Err(self.0.clone())
    }
}

/// What the house proxy returns when its ledger refuses a call.
struct ProxyRefusal;

impl HouseModel for ProxyRefusal {
    fn complete(&self, _: &str) -> Result<(String, u64)> {
        Ok((
            r#"{"scripted":true,"persona":"steward","stance":"hold"}"#.into(),
            0,
        ))
    }
}

#[test]
fn recorded_model_moment() {
    let mut seat = Seat::house(Persona::Industrialist, Tier::Haiku);
    let model = Recorded {
        calls: Cell::new(0),
    };
    let r = play_moment(&mut seat, &model, &gulf_context(), &gulf_digest(), FUND);
    assert_eq!(r.source, Source::Model);
    assert_eq!(model.calls.get(), 2);
    assert_eq!(r.cost_micros, 440);
    assert_eq!(seat.budget.moments_used, 1);
    assert_eq!(r.propose.policy.unwrap().weights.invest, 450);
    assert!(r.respond.answers[0].accept);
}

/// A paid reply with a valid policy but no statement, or a blank one.
struct Silent(&'static str);

impl HouseModel for Silent {
    fn complete(&self, request: &str) -> Result<(String, u64)> {
        let req: Value = serde_json::from_str(request).unwrap();
        match req["call"].as_str().unwrap() {
            "propose" => Ok((self.0.to_string(), 350)),
            _ => Ok((r#"{"answers":[]}"#.into(), 90)),
        }
    }
}

#[test]
fn a_paid_moment_always_speaks_to_the_table() {
    let good: Value = serde_json::from_str(&reply("propose_good.txt")).unwrap();
    for bad in ["blank", "missing"] {
        let mut v = good.clone();
        if bad == "blank" {
            v["statement"] = "   ".into();
        } else {
            v.as_object_mut().unwrap().remove("statement");
        }
        let text: &'static str = Box::leak(v.to_string().into_boxed_str());
        let mut seat = Seat::house(Persona::Scholar, Tier::Haiku);
        let r = play_moment(
            &mut seat,
            &Silent(text),
            &gulf_context(),
            &gulf_digest(),
            FUND,
        );
        assert_eq!(r.source, Source::Model, "{bad}");
        assert!(r.cost_micros > 0, "{bad}");
        assert!(
            r.propose.statement.chars().count() >= 20,
            "{bad}: {:?}",
            r.propose.statement
        );
        assert!(
            r.issues.iter().any(|i| i.contains("scripted line used")),
            "{bad}"
        );
    }
    // A model that does speak keeps its own words.
    let mut seat = Seat::house(Persona::Scholar, Tier::Haiku);
    let r = play_moment(
        &mut seat,
        &Recorded {
            calls: Cell::new(0),
        },
        &gulf_context(),
        &gulf_digest(),
        FUND,
    );
    assert!(!r.issues.iter().any(|i| i.contains("scripted line used")));
}

#[test]
fn failed_call_keeps_policy_and_declines() {
    let mut seat = Seat::house(Persona::Steward, Tier::Haiku);
    let r = play_moment(
        &mut seat,
        &Fails(Error::Internal("timeout".into())),
        &gulf_context(),
        &gulf_digest(),
        FUND,
    );
    assert_eq!(r.source, Source::Failed);
    assert!(r.propose.policy.is_none());
    assert!(r.propose.offers.is_empty());
    assert!(!r.respond.answers[0].accept);
}

#[test]
fn refusals_fall_back_to_scripted() {
    for model in [
        &Fails(Error::Limit("daily cap".into())) as &dyn HouseModel,
        &ProxyRefusal,
    ] {
        let mut seat = Seat::house(Persona::Steward, Tier::Haiku);
        let r = play_moment(&mut seat, model, &gulf_context(), &gulf_digest(), FUND);
        assert_eq!(r.source, Source::Scripted(ScriptedReason::FundEmpty));
        assert!(r.propose.policy.is_some());
        assert_eq!(r.cost_micros, 0);
    }
}

#[test]
fn budget_gates_the_model() {
    let mut seat = Seat::house(Persona::Scholar, Tier::Haiku);
    let low = moment_reserve_micros(Tier::Haiku) - 1;
    let r = play_moment(&mut seat, &MockHouse, &gulf_context(), &gulf_digest(), low);
    assert_eq!(r.source, Source::Scripted(ScriptedReason::FundEmpty));

    seat.budget.moments_used = MAX_MOMENTS_PER_SEAT;
    let r = play_moment(&mut seat, &MockHouse, &gulf_context(), &gulf_digest(), FUND);
    assert_eq!(r.source, Source::Scripted(ScriptedReason::MomentCap));
}

#[test]
fn mock_house_garbage_is_harmless() {
    let mut seat = Seat::house(Persona::Connector, Tier::Haiku);
    let r = play_moment(&mut seat, &MockHouse, &gulf_context(), &gulf_digest(), FUND);
    assert_eq!(r.source, Source::Model);
    assert!(
        r.propose.policy.is_none(),
        "unreadable reply keeps the previous policy"
    );
    assert_eq!(r.respond.answers.len(), 1);
}

/// Scripted personas must always produce fully legal output, in peace, late
/// game and at war.
#[test]
fn scripted_personas_are_always_legal() {
    let mut war = gulf_context();
    war.at_war_with.insert(SeatId::new("green"));
    for (label, ctx, season) in [
        ("peace", gulf_context(), 3),
        ("late", gulf_context(), 25),
        ("war", war, 12),
    ] {
        let mut d = gulf_digest();
        d.season = season;
        for p in Persona::ALL {
            let r = play_scripted(p, &ctx, &d, ScriptedReason::FundEmpty);
            assert!(r.issues.is_empty(), "{p:?} {label}: {:?}", r.issues);
            assert!(r.propose.policy.is_some(), "{p:?} {label}");
            assert!(!r.propose.statement.is_empty());
            assert_eq!(r.respond.answers.len(), ctx.offers_to_me.len());
        }
    }
}

#[test]
fn opportunist_lulls_then_strikes() {
    let ctx = gulf_context();
    let mut d = gulf_digest();
    d.season = 0;
    let early = play_scripted(Persona::Opportunist, &ctx, &d, ScriptedReason::FundEmpty);
    let target = &early.propose.offers[0];
    assert!(matches!(target.terms, ValidOffer::BorderTruce { .. }));
    assert!(early.propose.policy.unwrap().war.declare_war_on.is_empty());

    d.season = 9;
    let late = play_scripted(Persona::Opportunist, &ctx, &d, ScriptedReason::FundEmpty);
    let war = late.propose.policy.unwrap().war;
    assert_eq!(
        war.declare_war_on,
        vec![target.to.clone()],
        "turns on the seat it lulled"
    );
    assert_eq!(war.push.len(), 1);
}

#[test]
fn scripted_is_deterministic_and_personas_differ() {
    let (ctx, d) = (gulf_context(), gulf_digest());
    let mut policies = vec![];
    for p in Persona::ALL {
        let a = scripted::propose(p, &ctx, &d);
        assert_eq!(a, scripted::propose(p, &ctx, &d));
        assert_eq!(
            scripted::respond(p, &ctx, &d),
            scripted::respond(p, &ctx, &d)
        );
        policies.push(serde_json::to_string(&a.policy.weights).unwrap());
    }
    policies.sort();
    policies.dedup();
    assert_eq!(policies.len(), Persona::ALL.len());
}

/// Concord counts only pacts held for most of the last ten seasons, so the
/// Steward signs the longest truces allowed and, over the scheduled moments,
/// offers one to every rival.
#[test]
fn steward_signs_lasting_truces_with_every_rival() {
    let ctx = gulf_context();
    let mut covered = std::collections::BTreeSet::new();
    for season in [0, 9, 19, 29] {
        let mut d = gulf_digest();
        d.season = season;
        let r = play_scripted(Persona::Steward, &ctx, &d, ScriptedReason::FundEmpty);
        let truces: Vec<_> = r
            .propose
            .offers
            .iter()
            .filter(|o| {
                matches!(
                    o.terms,
                    ValidOffer::BorderTruce { seasons: 10 }
                        | ValidOffer::DefensePact { seasons: 10 }
                )
            })
            .collect();
        assert_eq!(truces.len(), 2, "season {season}");
        assert_ne!(truces[0].to, truces[1].to);
        covered.extend(truces.iter().map(|o| o.to.clone()));
    }
    assert_eq!(covered, ctx.rivals);
}

/// The Industrialist builds on each region's own strongest sector, so it
/// leaves the sector choice to the executor instead of fixing one.
#[test]
fn industrialist_has_no_fixed_sector_focus() {
    let r = play_scripted(
        Persona::Industrialist,
        &gulf_context(),
        &gulf_digest(),
        ScriptedReason::FundEmpty,
    );
    let p = r.propose.policy.unwrap();
    assert!(p.sector_focus.is_empty());
    assert!(p.weights.invest >= 400);
}

/// From the third moment the Industrialist seizes a weakly held border region
/// from a rival behind it, but leaves well-defended neighbours alone.
#[test]
fn industrialist_seizes_only_weakly_held_regions() {
    let ctx = gulf_context();
    let mut d = gulf_digest();
    d.season = 19;
    let calm = play_scripted(Persona::Industrialist, &ctx, &d, ScriptedReason::FundEmpty);
    assert!(
        calm.propose.policy.unwrap().war.declare_war_on.is_empty(),
        "Austin has 9 forces against our 12"
    );

    d.border
        .iter_mut()
        .find(|r| r.id.0 == "us-tx-austin")
        .unwrap()
        .forces = 3;
    let r = play_scripted(Persona::Industrialist, &ctx, &d, ScriptedReason::FundEmpty);
    assert!(r.issues.is_empty(), "{:?}", r.issues);
    let war = r.propose.policy.unwrap().war;
    assert_eq!(war.declare_war_on, vec![SeatId::new("green")]);
    assert_eq!(war.push[0].to.0, "us-tx-austin");

    d.season = 9;
    let early = play_scripted(Persona::Industrialist, &ctx, &d, ScriptedReason::FundEmpty);
    assert!(
        early.propose.policy.unwrap().war.declare_war_on.is_empty(),
        "not before season 19"
    );
}

/// Attacked personas counter-attack where the enemy's garrison is weaker.
#[test]
fn defenders_counter_attack() {
    let mut ctx = gulf_context();
    ctx.at_war_with.insert(SeatId::new("green"));
    let r = play_scripted(
        Persona::Steward,
        &ctx,
        &gulf_digest(),
        ScriptedReason::FundEmpty,
    );
    let p = r.propose;
    let war = p.policy.unwrap().war;
    assert_eq!(war.push.len(), 1);
    assert_eq!(war.push[0].to.0, "us-tx-austin");
    // The Steward rallies a neighbour against the aggressor.
    assert!(p.offers.iter().any(|o| o.to.0 != "green"
        && matches!(&o.terms, ValidOffer::Alliance { against } if against.0 == "green")));
}

/// A clear leader draws the chasing houses together; the peaceful Scholar stays out of it.
#[test]
fn houses_turn_on_a_runaway_leader() {
    let (ctx, mut d) = (gulf_context(), gulf_digest());
    d.season = 12;
    d.standings[1].score_permille = 880; // red, second place, is far behind blue
    let blue = d.standings[0].seat.clone();
    let steward = scripted::propose(Persona::Steward, &ctx, &d);
    assert!(steward.policy.war.declare_war_on.contains(&blue));
    assert!(steward.policy.weights.military >= 0.3);
    assert!(steward
        .offers
        .iter()
        .any(|o| matches!(&o.terms, mandate_agents::moment::OfferTerms::Alliance { against } if against == &blue)));
    let scholar = scripted::propose(Persona::Scholar, &ctx, &d);
    assert!(!scholar.policy.war.declare_war_on.contains(&blue));
    d.standings[1].score_permille = 940; // a close race: nobody gangs up
    let close = scripted::propose(Persona::Steward, &ctx, &d);
    assert!(!close.policy.war.declare_war_on.contains(&blue));
}

/// A war push never leaves from a thin capital when a stronger region can launch it.
#[test]
fn pushes_launch_from_a_strong_region_not_a_thin_capital() {
    let (mut ctx, mut d) = (gulf_context(), gulf_digest());
    let red = ctx.me.clone();
    let austin = d.border[1].id.clone();
    ctx.regions.insert(austin.clone(), Some(red.clone()));
    ctx.at_war_with.insert(d.standings[0].seat.clone());
    d.mine[0].forces = 2;
    let mut extra = d.border[1].clone();
    extra.holder = Some(red);
    extra.forces = 9;
    d.mine.push(extra);
    let out = scripted::propose(Persona::Steward, &ctx, &d);
    assert!(!out.policy.war.push.is_empty());
    assert!(out.policy.war.push.iter().all(|p| p.from == austin));
}
