use super::*;
use mandate_types::{FeedbackKind, MatchId};
use std::sync::atomic::{AtomicU64, Ordering};

struct Fixed(AtomicU64);
impl Clock for Fixed {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn store() -> (MemoryStore, Arc<Fixed>) {
    let clock = Arc::new(Fixed(AtomicU64::new(1_000_000)));
    let s = MemoryStore::with(
        clock.clone(),
        Arc::new(ControlCharFilter),
        "https://x.test/c",
    );
    (s, clock)
}
fn who() -> PlayerId {
    PlayerId::new("p1")
}
fn rep(summary: &str, m: Option<&str>) -> FeedbackReport {
    FeedbackReport {
        kind: FeedbackKind::Bug,
        summary: summary.into(),
        details: "details".into(),
        match_id: m.map(MatchId::new),
        season: None,
        moment: None,
    }
}
fn ctx() -> FeedbackContext {
    FeedbackContext {
        client_name: "c".into(),
        client_version: "1".into(),
        engine_version: "e".into(),
        rules_version: "r".into(),
        match_log: None,
    }
}

#[test]
fn refused_without_consent_then_saved_after() {
    let (s, _) = store();
    assert_eq!(s.consent(&who()).unwrap(), FeedbackConsent::Unknown);
    assert!(matches!(
        s.submit(&who(), rep("a", None), ctx()),
        Err(Error::Forbidden(_))
    ));
    s.set_consent(&who(), true).unwrap();
    assert!(!s.submit(&who(), rep("a", None), ctx()).unwrap().merged);
    s.set_consent(&who(), false).unwrap();
    assert_eq!(s.consent(&who()).unwrap(), FeedbackConsent::Revoked);
    assert!(s.submit(&who(), rep("b", None), ctx()).is_err());
}

#[test]
fn caps_and_filter_refuse() {
    let (s, _) = store();
    s.set_consent(&who(), true).unwrap();
    assert!(matches!(
        s.submit(&who(), rep(&"x".repeat(141), None), ctx()),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.submit(&who(), rep("bad\0", None), ctx()),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn duplicate_within_an_hour_merges_and_is_free() {
    let (s, clock) = store();
    s.set_consent(&who(), true).unwrap();
    let a = s.submit(&who(), rep("Same  Bug", None), ctx()).unwrap();
    let b = s.submit(&who(), rep("same bug", None), ctx()).unwrap();
    assert!(b.merged && a.id == b.id);
    clock.0.fetch_add(3_600, Ordering::SeqCst);
    assert!(
        !s.submit(&who(), rep("same bug", None), ctx())
            .unwrap()
            .merged
    );
}

#[test]
fn ten_a_day_and_three_per_match() {
    let (s, clock) = store();
    s.set_consent(&who(), true).unwrap();
    for i in 0..3 {
        s.submit(&who(), rep(&format!("m{i}"), Some("m1")), ctx())
            .unwrap();
    }
    assert!(matches!(
        s.submit(&who(), rep("m3", Some("m1")), ctx()),
        Err(Error::Limit(_))
    ));
    for i in 0..7 {
        s.submit(&who(), rep(&format!("n{i}"), None), ctx())
            .unwrap();
    }
    assert!(matches!(
        s.submit(&who(), rep("n7", None), ctx()),
        Err(Error::Limit(_))
    ));
    clock.0.fetch_add(86_400, Ordering::SeqCst);
    assert!(s.submit(&who(), rep("n7", None), ctx()).is_ok());
}

#[test]
fn held_report_is_saved_when_consent_page_approves() {
    let (s, _) = store();
    let (id, url) = s
        .hold_for_consent(&who(), rep("held", None), ctx())
        .unwrap();
    assert!(s.pending().unwrap().is_empty());
    let token = url.split("?t=").nth(1).unwrap();
    assert_eq!(s.approve_held(token).unwrap(), who());
    assert_eq!(s.pending().unwrap()[0].id, id);
    assert_eq!(s.consent(&who()).unwrap(), FeedbackConsent::Granted);
    assert!(s.approve_held(token).is_err(), "single use");
}

#[test]
fn held_expires_and_is_capped() {
    let (s, clock) = store();
    let (_, url) = s.hold_for_consent(&who(), rep("h0", None), ctx()).unwrap();
    for i in 1..3 {
        s.hold_for_consent(&who(), rep(&format!("h{i}"), None), ctx())
            .unwrap();
    }
    assert!(matches!(
        s.hold_for_consent(&who(), rep("h3", None), ctx()),
        Err(Error::Limit(_))
    ));
    clock.0.fetch_add(86_401, Ordering::SeqCst);
    assert!(s.approve_held(url.split("?t=").nth(1).unwrap()).is_err());
}

#[test]
fn status_updates_reach_the_reporter_only() {
    let (s, _) = store();
    s.set_consent(&who(), true).unwrap();
    let r = s.submit(&who(), rep("a", None), ctx()).unwrap();
    s.set_status(&r.id, FeedbackStatus::Triaged, None).unwrap();
    s.set_status(&r.id, FeedbackStatus::Fixed, Some("fixed in 0.2".into()))
        .unwrap();
    assert_eq!(s.updates_since(&who(), 0).unwrap().len(), 2);
    assert_eq!(
        s.updates_since(&who(), 1).unwrap()[0].status,
        FeedbackStatus::Fixed
    );
    assert!(s
        .updates_since(&PlayerId::new("other"), 0)
        .unwrap()
        .is_empty());
    assert!(s.pending().unwrap().is_empty());
}

#[test]
fn forget_deletes_everything_of_the_player() {
    let (s, _) = store();
    s.set_consent(&who(), true).unwrap();
    s.submit(&who(), rep("a", None), ctx()).unwrap();
    assert_eq!(s.forget_player(&who()).unwrap(), 1);
    assert_eq!(s.consent(&who()).unwrap(), FeedbackConsent::Unknown);
    assert!(s.pending().unwrap().is_empty());
}
