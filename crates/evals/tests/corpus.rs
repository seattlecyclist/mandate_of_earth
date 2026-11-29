//! Corpus format: synthetic cases round-trip, and the server's signed logs load as cases.

use mandate_engine::{testmap, Map, Tuning};
use mandate_evals::case::{self, Case};
use mandate_evals::synth;
use mandate_types::SeatKind;
use std::sync::Arc;

fn small() -> (Arc<Map>, Arc<Tuning>) {
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    (map, Arc::new(Tuning::default()))
}

#[test]
fn synthetic_cases_round_trip_through_jsonl() {
    let (map, t) = small();
    let cases = synth::corpus(&[map], &t, 1, 8, 4).unwrap();
    let dir = std::env::temp_dir().join(format!("moe-evals-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("c.jsonl");
    case::write(p.to_str().unwrap(), &cases).unwrap();
    let back = case::read(p.to_str().unwrap()).unwrap();
    assert_eq!(back, cases);
    // Seed 4 and 8 seat a stand-in player with a pseudonym and no persona.
    let p = &back[3].seats[0];
    assert_eq!((p.kind, p.persona.as_deref()), (SeatKind::PlayerMcp, None));
    assert!(back
        .iter()
        .all(|c| c.winner().is_some() && c.tuning.is_some()));
}

#[test]
fn signed_logs_and_older_records_load_as_cases() {
    let (map, t) = small();
    let c = synth::case(&map, &t, 3, 4).unwrap();
    let body = serde_json::to_string(&c).unwrap();
    let signed = serde_json::json!({"key_id": "00", "body": body, "sig": "00"}).to_string();
    assert_eq!(Case::parse(&signed).unwrap(), c);
    // A record from before build, tuning and standings were kept.
    let mut v = serde_json::to_value(&c).unwrap();
    for k in ["build", "tuning", "outcome", "standings"] {
        v.as_object_mut().unwrap().remove(k);
    }
    v["moments"] = serde_json::json!([]);
    let old = Case::parse(&v.to_string()).unwrap();
    assert_eq!((old.winner(), old.tuning), (None, None));
    assert!(Case::parse("{\"match_id\":1}").is_err());
}
