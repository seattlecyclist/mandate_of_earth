//! Digest building and house seat play.

use std::collections::BTreeMap;
use std::sync::Arc;

use mandate_agents::moment::{ValidOffer, ValidOfferOut, ValidPropose};
use mandate_agents::persona::Persona;
use mandate_engine::{testmap, Due, Map, Match, Tuning};
use mandate_match_server::bridge::{apply_propose, context, seat};
use mandate_match_server::digest::{digest, MAX_REGIONS};
use mandate_match_server::house::{self, House, ScriptedHouse};
use mandate_types::services::HouseModel;
use mandate_types::{Error, MatchId, Result};

fn new_match() -> Match {
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    let mut m = Match::new(map, Arc::new(Tuning::default()), 3, 4).unwrap();
    for _ in 0..5 {
        m.step().unwrap();
    }
    m
}

struct Fixed(Result<(String, u64)>);
impl HouseModel for Fixed {
    fn complete(&self, _: &str) -> Result<(String, u64)> {
        self.0.clone()
    }
}

#[test]
fn digest_puts_me_first_and_carries_fenced_inputs() {
    let m = new_match();
    let said = BTreeMap::from([(seat(1), "Blue keeps its word.".to_string())]);
    let d = digest(&m, 2, Due::Shock, &said, &[], Some("hold the coast".into()));
    assert_eq!(d.season, 6);
    assert_eq!(d.standings[0].seat, seat(2));
    assert_eq!(d.standings.len(), 4);
    assert!(d.standings.iter().any(|s| s.score_permille == 1000));
    let blue = d.standings.iter().find(|s| s.seat == seat(1)).unwrap();
    assert_eq!(blue.statement, "Blue keeps its word.");
    assert!(!d.mine.is_empty() && d.mine.len() <= MAX_REGIONS);
    assert!(d.mine.iter().all(|r| r.holder == Some(seat(2))));
    assert!(d.border.iter().all(|r| r.holder != Some(seat(2))));
    assert!(d.why.contains("shock"));
    assert_eq!(d.directive.as_deref(), Some("hold the coast"));
}

#[test]
fn scripted_house_plays_and_answers_for_free() {
    let mut m = new_match();
    let h = ScriptedHouse;
    assert!(h
        .model(&MatchId::new("x"), &seat(0), Persona::Steward)
        .is_none());
    let mut s = house::seat(Persona::Connector);
    let d = digest(&m, 0, Due::Scheduled, &BTreeMap::new(), &[], None);
    let r = house::propose(&mut s, None, &context(&m, 0, "m2"), &d, h.fund_left());
    assert_eq!(r.cost_micros, 0);
    let truce = ValidPropose {
        policy: None,
        offers: vec![ValidOfferOut {
            to: seat(1),
            terms: ValidOffer::BorderTruce { seasons: 2 },
        }],
        statement: String::new(),
        reason: String::new(),
    };
    apply_propose(&mut m, 0, &truce);
    let ctx = context(&m, 1, "m2");
    let mut s1 = house::seat(Persona::Steward);
    let a = house::respond(&mut s1, None, &ctx, &d, 0);
    assert_eq!(a.answers.len(), 1);
}

#[test]
fn model_answers_are_validated_and_failures_decline() {
    let mut m = new_match();
    let truce = ValidPropose {
        policy: None,
        offers: vec![ValidOfferOut {
            to: seat(1),
            terms: ValidOffer::BorderTruce { seasons: 2 },
        }],
        statement: String::new(),
        reason: String::new(),
    };
    apply_propose(&mut m, 0, &truce);
    let ctx = context(&m, 1, "m2");
    let id = ctx.offers_to_me[0].id.clone();
    let d = digest(&m, 1, Due::Scheduled, &BTreeMap::new(), &[], None);
    let yes = format!(r#"{{"answers":[{{"offer_id":"{id}","accept":true}}]}}"#);
    let rich = 10_000_000;
    let mut s = house::seat(Persona::Steward);
    let a = house::respond(&mut s, Some(&Fixed(Ok((yes, 210)))), &ctx, &d, rich);
    assert!(a.answers[0].accept);
    assert_eq!(s.budget.spent_micros, 210);
    let a = house::respond(
        &mut s,
        Some(&Fixed(Err(Error::Internal("timeout".into())))),
        &ctx,
        &d,
        rich,
    );
    assert!(!a.answers[0].accept, "a failed call declines");
    let a = house::respond(
        &mut s,
        Some(&Fixed(Err(Error::Limit("fund".into())))),
        &ctx,
        &d,
        rich,
    );
    assert_eq!(a.answers.len(), 1, "a refusal plays the scripted persona");
    // Injection in the model's reply cannot answer offers that do not exist.
    let evil = r#"{"answers":[{"offer_id":"o999","accept":true},{"offer_id":"x","accept":true}]}"#;
    let a = house::respond(&mut s, Some(&Fixed(Ok((evil.into(), 1)))), &ctx, &d, rich);
    assert!(a.answers.iter().all(|x| x.offer_id == id));
}

#[test]
fn path_notes_say_what_blocks_each_path() {
    let m = new_match();
    let notes = mandate_match_server::digest::path_notes(&m, 0);
    assert_eq!(notes.len(), 5);
    for (n, p) in notes
        .iter()
        .zip(["dominion", "ascendancy", "renown", "prosperity", "concord"])
    {
        assert!(n.starts_with(&format!("{p}: ")), "{n}");
    }
    assert!(
        notes[0].contains("needs") && notes[0].contains("opens season 15"),
        "{}",
        notes[0]
    );
    assert!(notes[3].contains("streak 0 of 3"), "{}", notes[3]);
    assert!(notes[4].contains("vote at season 30"), "{}", notes[4]);
}
