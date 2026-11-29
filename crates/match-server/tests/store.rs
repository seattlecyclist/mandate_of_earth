//! Log stores. The Postgres test runs when `MOE_MATCH_TEST_DATABASE_URL` is set.

use mandate_match_server::store::{LogStore, MemoryStore, PgStore, MAX_LOG_BYTES};
use mandate_types::MatchId;

fn exercise(s: &dyn LogStore, tag: &str) {
    let id = MatchId::new(format!("us-{tag}"));
    assert_eq!(s.load(&id).unwrap(), None);
    s.save(&id, r#"{"sig":"first"}"#).unwrap();
    s.save(&id, r#"{"sig":"forged"}"#).unwrap();
    assert_eq!(
        s.load(&id).unwrap().unwrap(),
        r#"{"sig":"first"}"#,
        "first write wins"
    );
    assert!(s
        .save(&MatchId::new("x"), &" ".repeat(MAX_LOG_BYTES + 1))
        .is_err());
    // Hostile ids are data, never SQL.
    let evil = MatchId::new("'; DROP TABLE match_logs; --");
    s.save(&evil, "{}").unwrap();
    assert_eq!(s.load(&evil).unwrap().as_deref(), Some("{}"));
    assert_eq!(s.load(&MatchId::new("z".repeat(500))).unwrap(), None);
    assert!(s.load(&id).unwrap().is_some());
    let links = [("pa".to_string(), "ka".to_string())];
    s.link(&id, &links).unwrap();
    s.link(&id, &[("pa".into(), "forged".into())]).unwrap();
    assert!(s.link(&id, &[("p".repeat(65), "k".into())]).is_err());
    s.link(&evil, &[("'; --".into(), "k".into())]).unwrap();
    // Public archives: first write wins, capped, hostile ids are data.
    assert_eq!(s.load_public(&id).unwrap(), None);
    s.save_public(&id, r#"{"a":1}"#).unwrap();
    s.save_public(&id, r#"{"a":2}"#).unwrap();
    assert_eq!(s.load_public(&id).unwrap().as_deref(), Some(r#"{"a":1}"#));
    assert!(matches!(
        s.save_public(&id, &" ".repeat(MAX_LOG_BYTES + 1)),
        Err(mandate_types::Error::Limit(_))
    ));
    s.save_public(&evil, "{}").unwrap();
    assert_eq!(s.load_public(&evil).unwrap().as_deref(), Some("{}"));
    assert_eq!(s.load_public(&MatchId::new("z".repeat(500))).unwrap(), None);
}

#[test]
fn memory_store() {
    let s = MemoryStore::default();
    exercise(&s, "mem");
    assert_eq!(
        s.links(&MatchId::new("us-mem")),
        vec![("pa".to_string(), "ka".to_string())],
        "first write wins"
    );
}

#[test]
fn postgres_store() {
    let Ok(url) = std::env::var("MOE_MATCH_TEST_DATABASE_URL") else {
        eprintln!("MOE_MATCH_TEST_DATABASE_URL unset: skipped");
        return;
    };
    let s = PgStore::connect(&url).unwrap();
    let tag = format!("{}", std::process::id());
    exercise(&s, &tag);
    // A second connection sees the same rows (survives a restart).
    let again = PgStore::connect(&url).unwrap();
    assert!(again
        .load(&MatchId::new(format!("us-{tag}")))
        .unwrap()
        .is_some());
}
