//! Signed logs: sign, verify, replay, and reject tampering.

use std::sync::Arc;

use mandate_engine::{testmap, Map, Match, Tuning};
use mandate_match_server::bridge::seat;
use mandate_match_server::log::{
    influence, verify, verify_replay, verifying_key, Record, SeatRecord, Signer,
};
use mandate_types::{MatchId, SeatKind};

fn setup() -> (Arc<Map>, Arc<Tuning>, Record) {
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    let tuning = Arc::new(Tuning::default());
    let mut m = Match::new(map.clone(), tuning.clone(), 11, 4).unwrap();
    m.run_to_end();
    let seats = (0..4)
        .map(|b| SeatRecord {
            seat: seat(b),
            kind: SeatKind::House,
            persona: Some("steward".into()),
            player: None,
            civ: Some(format!("Civ {}", b % 3)),
        })
        .collect();
    let r = Record {
        match_id: MatchId::new("us-1"),
        country: "us".into(),
        started_at: 1_800_000_000,
        seats,
        moments: vec![],
        engine: m.log().clone(),
        build: "test".into(),
        tuning: Some((*tuning).clone()),
        outcome: m.outcome(),
        standings: m.standings(),
    };
    (map, tuning, r)
}

#[test]
fn signed_log_verifies_and_replays() {
    let (map, tuning, r) = setup();
    let s = Signer::from_seed([7; 32]);
    let log = s.sign(&r);
    let (back, state) = verify_replay(&log, &s.verifying_key(), map, tuning).unwrap();
    assert_eq!(back, r);
    assert_eq!(state.hash(), *r.engine.hashes.last().unwrap());
    // Through JSON and a published hex key, as a third party would.
    let json = serde_json::to_string(&log).unwrap();
    let pubhex: String = s
        .verifying_key()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert!(verify(
        &serde_json::from_str(&json).unwrap(),
        &verifying_key(&pubhex).unwrap()
    )
    .is_ok());
}

#[test]
fn tampering_is_rejected() {
    let (map, tuning, r) = setup();
    let s = Signer::from_seed([7; 32]);
    let key = s.verifying_key();
    let log = s.sign(&r);
    let mut forged = log.clone();
    forged.body = forged.body.replace("steward", "opportunist");
    assert!(verify(&forged, &key).is_err());
    // A validly signed log whose hashes were rewritten before signing fails the replay.
    let mut bad = r.clone();
    bad.engine.hashes[5] ^= 1;
    assert!(verify_replay(&s.sign(&bad), &key, map, tuning).is_err());
    // Another key, a garbage signature, or an oversized body.
    let other = Signer::from_seed([8; 32]);
    assert!(verify(&log, &other.verifying_key()).is_err());
    let mut junk = log.clone();
    junk.sig = "zz".repeat(64);
    assert!(verify(&junk, &key).is_err());
    let mut huge = log;
    huge.body = " ".repeat(5 << 20);
    assert!(verify(&huge, &key).is_err());
}

#[test]
fn signer_never_prints_the_secret() {
    let s = Signer::from_hex(&"ab".repeat(32)).unwrap();
    assert!(!format!("{s:?}").contains("abab"));
    assert!(Signer::from_hex("short").is_err());
}

#[test]
fn logs_signed_before_the_eval_fields_still_parse_and_replay() {
    let (map, tuning, r) = setup();
    let mut v = serde_json::to_value(&r).unwrap();
    for k in ["build", "tuning", "outcome", "standings"] {
        v.as_object_mut().unwrap().remove(k);
    }
    let old: Record = serde_json::from_value(v).unwrap();
    assert_eq!(
        (old.build.as_str(), &old.tuning, old.standings.len()),
        ("", &None, 0)
    );
    let s = Signer::from_seed([7; 32]);
    assert!(verify_replay(&s.sign(&old), &s.verifying_key(), map, tuning).is_ok());
}

#[test]
fn pseudonyms_are_stable_per_match_and_unlinkable_across_matches() {
    let s = Signer::from_seed([7; 32]);
    let (a, b) = (MatchId::new("us-1"), MatchId::new("us-2"));
    assert_eq!(s.pseudonym(&a, "player-9"), s.pseudonym(&a, "player-9"));
    assert_ne!(s.pseudonym(&a, "player-9"), s.pseudonym(&b, "player-9"));
    assert_ne!(
        s.pseudonym(&a, "player-9"),
        Signer::from_seed([8; 32]).pseudonym(&a, "player-9")
    );
    assert!(!s.pseudonym(&a, "player-9").contains("player"));
}

#[test]
fn player_keys_are_stable_across_matches_and_unlike_any_pseudonym() {
    let s = Signer::from_seed([7; 32]);
    let k = s.player_key("player-9");
    assert_eq!(k, s.player_key("player-9"));
    assert_ne!(k, s.player_key("player-8"));
    assert_ne!(k, Signer::from_seed([8; 32]).player_key("player-9"));
    assert_ne!(
        &k[1..],
        &s.pseudonym(&MatchId::new("us-1"), "player-9")[1..]
    );
    assert!(!k.contains("player"));
}

#[test]
fn influence_is_each_civs_share_of_the_population_it_ends_with() {
    let (map, tuning, r) = setup();
    let s = Signer::from_seed([7; 32]);
    let (r, end) = verify_replay(&s.sign(&r), &s.verifying_key(), map, tuning).unwrap();
    let inf = influence(&r, &end);
    // Seats 0 and 3 both play "Civ 0", so their shares merge.
    assert_eq!(inf.len(), 3);
    let total: u32 = inf.iter().map(|s| s.share_permille).sum();
    assert!((998..=1002).contains(&total), "{total}");
    let mut no_civ = r.clone();
    no_civ.seats[1].civ = None;
    assert_eq!(influence(&no_civ, &end).len(), 2);
    assert!(
        influence(&no_civ, &end)
            .iter()
            .map(|s| s.share_permille)
            .sum::<u32>()
            < total
    );
}
