//! Pulling from the archive. Runs when `MOE_EVALS_TEST_DATABASE_URL` points at a scratch database.

use mandate_engine::{testmap, Map, Tuning};
use mandate_evals::{pull, synth};
use postgres::{Client, NoTls};
use std::sync::Arc;

#[test]
fn pulls_signed_logs_with_feedback_counts_and_no_text() {
    let Ok(url) = std::env::var("MOE_EVALS_TEST_DATABASE_URL") else {
        eprintln!("MOE_EVALS_TEST_DATABASE_URL unset: skipped");
        return;
    };
    let mut db = Client::connect(&url, NoTls).unwrap();
    db.batch_execute(
        "DROP TABLE IF EXISTS match_logs, feedback_reports, match_player_links;
         CREATE TABLE match_player_links (match_id TEXT NOT NULL, pseudonym TEXT NOT NULL, player_key TEXT NOT NULL, PRIMARY KEY (match_id, pseudonym));
         CREATE TABLE match_logs (match_id TEXT PRIMARY KEY, signed TEXT NOT NULL, saved_at TIMESTAMPTZ NOT NULL DEFAULT now());
         CREATE TABLE feedback_reports (id text PRIMARY KEY, player text NOT NULL, report text NOT NULL, match_id text);",
    )
    .unwrap();
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    let c = synth::case(&map, &Arc::new(Tuning::default()), 4, 4).unwrap();
    let mut rec = serde_json::to_value(&c).unwrap();
    rec["moments"] = serde_json::json!([{"season": 0, "seat": "red", "source": "deadline", "statement": "call me at 555-0100", "reason": "secret plan", "cost_micros": 0, "round": "propose"}]);
    let signed =
        serde_json::json!({"key_id": "00", "body": rec.to_string(), "sig": "00"}).to_string();
    db.execute(
        "INSERT INTO match_logs (match_id, signed) VALUES ($1, $2)",
        &[&c.match_id, &signed],
    )
    .unwrap();
    for (i, kind) in ["balance", "balance", "bug"].iter().enumerate() {
        let report = serde_json::json!({"kind": kind, "summary": "private words", "details": ""})
            .to_string();
        db.execute(
            "INSERT INTO feedback_reports (id, player, report, match_id) VALUES ($1, 'pl', $2, $3)",
            &[&format!("f{i}"), &report, &c.match_id],
        )
        .unwrap();
    }
    let pseudonym = c.seats[0].player.clone().expect("seed 4 seats a player");
    db.execute(
        "INSERT INTO match_player_links VALUES ($1, $2, 'kstable'), ($1, 'pother', 'kx')",
        &[&c.match_id, &pseudonym],
    )
    .unwrap();
    let got = pull::pull(&url, 0, 10).unwrap();
    assert_eq!(got[0].seats[0].player_key.as_deref(), Some("kstable"));
    assert!(got[0].seats[1..].iter().all(|s| s.player_key.is_none()));
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].feedback["balance"], got[0].feedback["bug"]), (2, 1));
    assert_eq!(got[0].moments[0].source, "deadline");
    let line = serde_json::to_string(&got[0]).unwrap();
    for private in ["555-0100", "secret plan", "private words", "\"pl\""] {
        assert!(!line.contains(private), "{private} leaked into the corpus");
    }
    assert!(pull::pull(&url, i64::MAX / 2, 10).unwrap().is_empty());
}
