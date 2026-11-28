//! Behaviour tests against the mock backend. No network, no key.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use mandate_house_proxy::config::USD;
use mandate_house_proxy::*;
use mandate_types::services::HouseModel;
use mandate_types::{MatchId, PlayerId, SeatId};

struct TestClock(AtomicU64);
impl Clock for TestClock {
    fn day(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn req(m: &str, bucket: Bucket) -> Request {
    Request {
        match_id: MatchId::new(m),
        seat: SeatId::new("s1"),
        bucket,
        persona: "Pragmatist".into(),
        prompt: "x".repeat(2000),
        max_output_tokens: 256,
        account: Some(PlayerId::new("p1")),
    }
}

fn proxy(cfg: Config) -> (HouseProxy, Arc<MockBackend>, Arc<TestClock>) {
    let be = Arc::new(MockBackend::default());
    let clock = Arc::new(TestClock(AtomicU64::new(10)));
    let p = HouseProxy::with_parts(cfg, be.clone(), Arc::new(DefaultScripted), clock.clone());
    (p, be, clock)
}

#[test]
fn model_call_is_metered_per_match_and_bucket() {
    let (p, be, _) = proxy(Config::default());
    let Outcome::Model { cost_micros, .. } = p.call(&req("m1", Bucket::HouseSeats)) else {
        panic!("expected model")
    };
    assert!(
        cost_micros > 0 && cost_micros < USD / 100,
        "a Haiku moment costs under a cent, got {cost_micros}"
    );
    assert_eq!(p.ledger().match_spend(&MatchId::new("m1")), cost_micros);
    assert_eq!(p.ledger().bucket_spend(Bucket::HouseSeats), cost_micros);
    assert_eq!(p.ledger().fund_remaining(), 100 * USD - cost_micros);
    assert_eq!(be.calls(), 1);
}

#[test]
fn daily_cap_falls_back_then_resets_next_day() {
    let cfg = Config {
        daily_cap: 5_000,
        ..Config::default()
    };
    let (p, be, clock) = proxy(cfg);
    let mut model_calls = 0;
    for _ in 0..10 {
        match p.call(&req("m1", Bucket::HouseSeats)) {
            Outcome::Model { .. } => model_calls += 1,
            Outcome::Scripted { reason, .. } => assert_eq!(reason, Denied::DailyCap),
        }
    }
    assert!((1..10).contains(&model_calls));
    assert_eq!(be.calls(), model_calls);
    clock.0.store(11, Ordering::SeqCst);
    assert!(matches!(
        p.call(&req("m2", Bucket::HouseSeats)),
        Outcome::Model { .. }
    ));
}

#[test]
fn bucket_and_total_caps_are_enforced() {
    let cfg = Config {
        bucket_caps: vec![(Bucket::Starter, 10_000), (Bucket::HouseSeats, 0)],
        ..Config::default()
    };
    let (p, _, _) = proxy(cfg);
    let Outcome::Scripted { reason, .. } = p.call(&req("m", Bucket::HouseSeats)) else {
        panic!()
    };
    assert_eq!(reason, Denied::BucketCap);

    let (p, _, _) = proxy(Config {
        total_cap: 1_000,
        ..Config::default()
    });
    let Outcome::Scripted { reason, .. } = p.call(&req("m", Bucket::HouseSeats)) else {
        panic!()
    };
    assert_eq!(reason, Denied::TotalCap);
}

#[test]
fn spend_never_exceeds_the_total_even_across_many_calls() {
    let cfg = Config {
        total_cap: 50_000,
        daily_cap: 50_000,
        per_match_cap: 50_000,
        ..Config::default()
    };
    let (p, _, _) = proxy(cfg);
    for i in 0..200 {
        p.call(&req(&format!("m{i}"), Bucket::HouseSeats));
    }
    assert!(p.ledger().report().total_spent <= 50_000);
    assert!(p.ledger().report().fallbacks > 0);
}

#[test]
fn per_match_cap() {
    let (p, _, _) = proxy(Config {
        per_match_cap: 5_000,
        ..Config::default()
    });
    let outs: Vec<_> = (0..6)
        .map(|_| p.call(&req("m1", Bucket::HouseSeats)))
        .collect();
    assert!(outs.iter().any(|o| matches!(
        o,
        Outcome::Scripted {
            reason: Denied::MatchCap,
            ..
        }
    )));
    assert!(matches!(
        p.call(&req("other", Bucket::HouseSeats)),
        Outcome::Model { .. }
    ));
}

#[test]
fn starter_matches_are_limited_per_account() {
    let (p, _, _) = proxy(Config {
        starter_matches_per_account: 2,
        ..Config::default()
    });
    for m in ["a", "b"] {
        assert!(matches!(
            p.call(&req(m, Bucket::Starter)),
            Outcome::Model { .. }
        ));
    }
    // Same match again is fine; a third match is not.
    assert!(matches!(
        p.call(&req("a", Bucket::Starter)),
        Outcome::Model { .. }
    ));
    let Outcome::Scripted { reason, .. } = p.call(&req("c", Bucket::Starter)) else {
        panic!()
    };
    assert_eq!(reason, Denied::StarterLimit);
    let mut anon = req("d", Bucket::Starter);
    anon.account = None;
    assert!(matches!(
        p.call(&anon),
        Outcome::Scripted {
            reason: Denied::StarterLimit,
            ..
        }
    ));
}

#[test]
fn kill_switch_forces_scripted_and_makes_no_backend_call() {
    let (p, be, _) = proxy(Config::default());
    p.ledger().set_kill_switch(true);
    let out = p.call(&req("m", Bucket::Headliner));
    assert_eq!(
        out,
        Outcome::Scripted {
            text: out.text().to_owned(),
            reason: Denied::KillSwitch
        }
    );
    assert!(out.text().contains("Pragmatist"));
    assert_eq!(be.calls(), 0);
    p.ledger().set_kill_switch(false);
    assert!(matches!(
        p.call(&req("m", Bucket::Headliner)),
        Outcome::Model { .. }
    ));
}

#[test]
fn backend_failure_falls_back_and_charges_nothing() {
    let be = Arc::new(MockBackend::failing());
    let p = HouseProxy::new(Config::default(), be);
    let Outcome::Scripted { reason, .. } = p.call(&req("m", Bucket::HouseSeats)) else {
        panic!()
    };
    assert_eq!(reason, Denied::BackendError);
    assert_eq!(p.ledger().report().total_spent, 0);
    assert_eq!(
        p.ledger().fund_remaining(),
        100 * USD,
        "reservation released"
    );
}

#[test]
fn oversized_prompt_is_refused() {
    let (p, be, _) = proxy(Config {
        max_prompt_bytes: 100,
        ..Config::default()
    });
    assert!(matches!(
        p.call(&req("m", Bucket::HouseSeats)),
        Outcome::Scripted {
            reason: Denied::PromptTooLarge,
            ..
        }
    ));
    assert_eq!(be.calls(), 0);
}

#[test]
fn headliner_costs_more_than_haiku_and_cache_hits_are_reported() {
    let (p, _, _) = proxy(Config::default());
    let Outcome::Model {
        cost_micros: haiku, ..
    } = p.call(&req("a", Bucket::HouseSeats))
    else {
        panic!()
    };
    let Outcome::Model {
        cost_micros: sonnet,
        ..
    } = p.call(&req("b", Bucket::Headliner))
    else {
        panic!()
    };
    assert!(sonnet > haiku);
    assert_eq!(p.ledger().report().cache_hit_percent, 80);
}

#[test]
fn snapshot_survives_restart() {
    let (p, _, _) = proxy(Config::default());
    p.call(&req("m", Bucket::HouseSeats));
    let json = serde_json::to_string(&p.ledger().snapshot()).unwrap();
    let spent = p.ledger().report().total_spent;
    let (p2, _, _) = proxy(Config::default());
    let p2 = p2.restore(serde_json::from_str(&json).unwrap());
    assert_eq!(p2.ledger().report().total_spent, spent);
    assert_eq!(p2.ledger().match_spend(&MatchId::new("m")), spent);
}

#[test]
fn concurrent_calls_respect_the_cap() {
    let cfg = Config {
        total_cap: 40_000,
        daily_cap: 40_000,
        per_match_cap: 40_000,
        ..Config::default()
    };
    let (p, _, _) = proxy(cfg);
    std::thread::scope(|s| {
        for t in 0..8 {
            let p = p.clone();
            s.spawn(move || {
                for i in 0..20 {
                    p.call(&req(&format!("m{t}-{i}"), Bucket::HouseSeats));
                }
            });
        }
    });
    assert!(p.ledger().report().total_spent <= 40_000);
}

#[test]
fn house_model_trait_adapter_returns_zero_cost_when_scripted() {
    let (p, _, _) = proxy(Config::default());
    let seat = p.for_seat(
        MatchId::new("m"),
        SeatId::new("s"),
        Bucket::HouseSeats,
        "Hawk",
    );
    let (text, cost) = seat.complete("hello").unwrap();
    assert!(!text.is_empty() && cost > 0);
    p.ledger().set_kill_switch(true);
    let (text, cost) = seat.complete("hello").unwrap();
    assert!(text.contains("Hawk") && cost == 0);
}

#[test]
fn api_key_never_prints() {
    std::env::set_var("MOE_TEST_KEY_X", "sk-ant-secret-value");
    let k = ApiKey::from_env("MOE_TEST_KEY_X").unwrap();
    assert!(!format!("{k:?}").contains("secret"));
    assert!(ApiKey::from_env("MOE_TEST_KEY_MISSING").is_err());
}
