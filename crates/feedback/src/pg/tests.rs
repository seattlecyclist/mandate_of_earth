//! Run with `MOE_FEEDBACK_TEST_DATABASE_URL=postgres://...` on a scratch database; skipped otherwise.
use super::*;
use mandate_types::{FeedbackKind, MatchId};

fn store() -> Option<PgStore> {
    let url = std::env::var("MOE_FEEDBACK_TEST_DATABASE_URL").ok()?;
    let s = PgStore::connect(&url, "https://x.test/c").unwrap();
    s.client()
        .unwrap()
        .batch_execute(
            "TRUNCATE feedback_reports, feedback_consent, feedback_updates, feedback_held",
        )
        .unwrap();
    Some(s)
}
fn rep(summary: &str, m: Option<&str>) -> FeedbackReport {
    FeedbackReport {
        kind: FeedbackKind::Bug,
        summary: summary.into(),
        details: "d".into(),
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
fn consent_limits_dedupe_triage_and_forget() {
    let Some(s) = store() else { return };
    let p = PlayerId::new("p1");
    assert!(matches!(
        s.submit(&p, rep("a", None), ctx()),
        Err(Error::Forbidden(_))
    ));
    s.set_consent(&p, true).unwrap();
    let a = s.submit(&p, rep("a", None), ctx()).unwrap();
    assert!(s.submit(&p, rep("A", None), ctx()).unwrap().merged);
    for i in 0..3 {
        s.submit(&p, rep(&format!("m{i}"), Some("m1")), ctx())
            .unwrap();
    }
    assert!(matches!(
        s.submit(&p, rep("m9", Some("m1")), ctx()),
        Err(Error::Limit(_))
    ));
    assert_eq!(s.pending().unwrap().len(), 4);
    s.set_status(&a.id, FeedbackStatus::Triaged, Some("n".into()))
        .unwrap();
    assert_eq!(
        s.updates_since(&p, 0).unwrap()[0].note.as_deref(),
        Some("n")
    );
    assert_eq!(s.pending().unwrap().len(), 3);
    assert_eq!(s.forget_player(&p).unwrap(), 4);
    assert_eq!(s.consent(&p).unwrap(), FeedbackConsent::Unknown);
}

#[test]
fn held_report_released_by_consent_page_once() {
    let Some(s) = store() else { return };
    let p = PlayerId::new("p2");
    let (_, url) = s.hold_for_consent(&p, rep("held", None), ctx()).unwrap();
    let t = url.split("?t=").nth(1).unwrap();
    assert_eq!(s.approve_held(t).unwrap(), p);
    assert_eq!(s.pending().unwrap().len(), 1);
    assert!(s.approve_held(t).is_err());
}
