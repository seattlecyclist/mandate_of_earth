//! Sealed snapshots: refused when changed, versioned, and written by a
//! journal that stops writing once it has handed its matches over.

use std::sync::Arc;
use std::time::Duration;

use mandate_agents::persona::Persona;
use mandate_match_server::durable::{
    seal, unseal, Journal, LiveStore, MemoryLive, Saved, SAVED_VERSION,
};
use mandate_match_server::log::Signer;
use mandate_match_server::rooms::{Occupant, Started};
use mandate_types::{MatchId, PlayerId};

fn saved(id: &str) -> Saved {
    Saved {
        v: SAVED_VERSION,
        started: Started {
            id: MatchId::new(id),
            country: "us".into(),
            starts_at: 7,
            seed: 9,
            seats: vec![
                Occupant::Player(PlayerId::new("acct-1"), None),
                Occupant::House(Persona::ALL[0]),
            ],
        },
        log: None,
        moments: vec![],
        statements: Default::default(),
        k: 0,
        budgets: Default::default(),
        last_call: Default::default(),
        directives: Default::default(),
        events: vec![],
        round: None,
    }
}

#[test]
fn a_sealed_snapshot_round_trips_and_refuses_changes() {
    let signer = Signer::from_seed([1; 32]);
    let s = saved("us-1");
    let sealed = seal(&signer, &s).unwrap();
    assert_eq!(unseal(&signer, &sealed).unwrap(), s);

    let changed = sealed.replace("acct-1", "acct-2");
    assert!(unseal(&signer, &changed).is_err(), "edited row is refused");
    let other = Signer::from_seed([2; 32]);
    assert!(unseal(&other, &sealed).is_err(), "another key is refused");

    let mut old = s.clone();
    old.v = SAVED_VERSION + 1;
    let sealed = seal(&signer, &old).unwrap();
    assert!(
        unseal(&signer, &sealed).is_err(),
        "another version is refused"
    );
}

#[test]
fn a_snapshot_signature_is_not_a_match_log_signature() {
    let signer = Signer::from_seed([1; 32]);
    let sealed = seal(&signer, &saved("us-1")).unwrap();
    let as_log = serde_json::from_str(&sealed).unwrap();
    assert!(mandate_match_server::log::verify(&as_log, &signer.verifying_key()).is_err());
}

#[test]
fn the_journal_keeps_the_newest_snapshot_and_stops_after_close() {
    let signer = Signer::from_seed([1; 32]);
    let store = Arc::new(MemoryLive::default());
    let j = Journal::new(store.clone());
    let (mut a, b) = (saved("us-1"), saved("us-2"));
    for k in 1..=5 {
        a.k = k;
        j.put(&a.started.id, seal(&signer, &a).unwrap());
    }
    j.put(&b.started.id, seal(&signer, &b).unwrap());
    assert!(j.flush(Duration::from_secs(5)));
    let (all, bad) = j.load(&signer).unwrap();
    assert_eq!(bad, 0);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].k, 5, "newest snapshot wins");

    j.remove(&b.started.id);
    assert!(j.close(Duration::from_secs(5)));
    a.k = 99;
    j.put(&a.started.id, seal(&signer, &a).unwrap());
    std::thread::sleep(Duration::from_millis(50));
    let (all, _) = j.load(&signer).unwrap();
    assert_eq!(all.len(), 1, "removed match is gone");
    assert_eq!(all[0].k, 5, "nothing is written after close");
}

#[test]
fn a_row_under_the_wrong_id_is_refused() {
    let signer = Signer::from_seed([1; 32]);
    let store = Arc::new(MemoryLive::default());
    store
        .put(
            &MatchId::new("us-9"),
            &seal(&signer, &saved("us-1")).unwrap(),
        )
        .unwrap();
    store.put(&MatchId::new("us-3"), "not json").unwrap();
    let (all, bad) = Journal::new(store).load(&signer).unwrap();
    assert!(all.is_empty());
    assert_eq!(bad, 2);
}

#[test]
fn postgres_keeps_one_row_per_running_match() {
    let Ok(url) = std::env::var("MOE_MATCH_TEST_DATABASE_URL") else {
        eprintln!("MOE_MATCH_TEST_DATABASE_URL unset: skipped");
        return;
    };
    use mandate_match_server::durable::PgLive;
    let signer = Signer::from_seed([1; 32]);
    let store = Arc::new(PgLive::connect(&url).unwrap());
    let id = MatchId::new("us-pg-test");
    let mut s = saved(&id.0);
    store.put(&id, &seal(&signer, &s).unwrap()).unwrap();
    s.k = 3;
    store.put(&id, &seal(&signer, &s).unwrap()).unwrap();
    let j = Journal::new(store.clone());
    let (all, _) = j.load(&signer).unwrap();
    let mine: Vec<_> = all.iter().filter(|x| x.started.id == id).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].k, 3, "upsert keeps the newest");
    store.remove(&id).unwrap();
    assert!(store.all().unwrap().iter().all(|(m, _)| *m != id));
}
