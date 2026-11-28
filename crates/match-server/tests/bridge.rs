//! Engine <-> agents bridge: contexts, answers and hostile input.

use std::sync::Arc;

use mandate_agents::budget::ScriptedReason;
use mandate_agents::harness::play_scripted;
use mandate_agents::moment::{Answer, ValidOffer, ValidOfferOut, ValidRespond};
use mandate_agents::persona::Persona;
use mandate_agents::sample::gulf_digest;
use mandate_agents::validate_propose;
use mandate_engine::{testmap, Map, Match, Tuning};
use mandate_match_server::bridge::{self, apply_propose, apply_respond, context, offer_id, seat};
use mandate_types::SeatId;

fn new_match() -> Match {
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    Match::new(map, Arc::new(Tuning::default()), 7, 4).unwrap()
}

#[test]
fn context_lists_rivals_regions_and_vocabulary() {
    let m = new_match();
    let c = context(&m, 0, "m1");
    assert_eq!(c.me, seat(0));
    assert_eq!(c.rivals.len(), 3);
    assert!(!c.rivals.contains(&seat(0)));
    assert_eq!(c.regions.len(), 48);
    assert!(c.sectors.contains("know") && c.hazards.contains("storm"));
    assert!(c.offers_to_me.is_empty());
    assert_eq!(bridge::bloc(&SeatId::new("gold"), 4), Some(3));
    assert_eq!(bridge::bloc(&SeatId::new("teal"), 4), None);
}

#[test]
fn every_persona_plays_a_full_moment_round() {
    for persona in [
        Persona::Industrialist,
        Persona::Steward,
        Persona::Connector,
        Persona::Opportunist,
        Persona::Scholar,
    ] {
        let mut m = new_match();
        for b in 0..4 {
            let ctx = context(&m, b, "m1");
            let r = play_scripted(persona, &ctx, &gulf_digest(), ScriptedReason::FundEmpty);
            apply_propose(&mut m, b, &r.propose);
        }
        for b in 0..4 {
            let ctx = context(&m, b, "m1");
            let r = play_scripted(persona, &ctx, &gulf_digest(), ScriptedReason::FundEmpty);
            apply_respond(&mut m, b, &r.respond);
        }
        assert!(m.state().pending.is_empty(), "{persona:?} left offers open");
        m.run_to_end();
        assert!(m.is_over());
    }
}

#[test]
fn offer_reaches_recipient_and_answer_applies() {
    let mut m = new_match();
    let p = mandate_agents::moment::ValidPropose {
        policy: None,
        offers: vec![ValidOfferOut {
            to: seat(1),
            terms: ValidOffer::BorderTruce { seasons: 3 },
        }],
        statement: String::new(),
        reason: String::new(),
    };
    let made = apply_propose(&mut m, 0, &p);
    assert_eq!(made.len(), 1);
    let c = context(&m, 1, "m1");
    assert_eq!(c.offers_to_me.len(), 1);
    assert_eq!(c.offers_to_me[0].id, offer_id(made[0]));
    assert_eq!(c.offers_to_me[0].from, seat(0));
    // A third seat cannot answer someone else's offer.
    let yes = ValidRespond {
        answers: vec![Answer {
            offer_id: offer_id(made[0]),
            accept: true,
            reply: String::new(),
        }],
    };
    apply_respond(&mut m, 2, &yes);
    assert_eq!(m.state().pending.len(), 1);
    apply_respond(&mut m, 1, &yes);
    assert!(m.state().pending.is_empty());
    assert_eq!(m.state().pacts.len(), 1);
}

#[test]
fn hostile_answers_lose_only_their_own_moves() {
    let mut m = new_match();
    let ctx = context(&m, 0, "m1");
    let hostile = r#"{"policy":{"weights":{"invest":1e308,"military":-5},
        "targets":["t-99-99","../../etc"],"reserve":9,
        "war":{"declare_war_on":["red","nobody"]}},
        "offers":[{"to":"red","type":"border_truce","seasons":3},
                  {"to":"blue","type":"tribute","share":5,"seasons":999,"direction":"demand"}],
        "statement":"<script>alert(1)</script>"}"#;
    let (v, _) = validate_propose(hostile, &ctx);
    apply_propose(&mut m, 0, &v);
    assert!(m.state().blocs.iter().all(|b| b.at_war == 0));
    assert!(m.state().pending.iter().all(|p| p.from == 0 && p.to != 0));
    let bogus = ValidRespond {
        answers: vec![Answer {
            offer_id: "o4294967295".into(),
            accept: true,
            reply: String::new(),
        }],
    };
    apply_respond(&mut m, 1, &bogus);
    m.run_to_end();
    let again = mandate_engine::replay(
        Arc::new(m.map().clone()),
        Arc::new(Tuning::default()),
        m.log(),
    )
    .unwrap();
    assert_eq!(again.hash(), m.state().hash());
}
