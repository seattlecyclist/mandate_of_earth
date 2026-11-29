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
fn house_model_trait_adapter_returns_limit_error_when_refused() {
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
    assert!(matches!(
        seat.complete("hello"),
        Err(mandate_types::Error::Limit(_))
    ));
}

#[test]
fn api_key_never_prints() {
    std::env::set_var("MOE_TEST_KEY_X", "sk-ant-secret-value");
    let k = ApiKey::from_env("MOE_TEST_KEY_X").unwrap();
    assert!(!format!("{k:?}").contains("secret"));
    assert!(ApiKey::from_env("MOE_TEST_KEY_MISSING").is_err());
}

mod anthropic {
    use super::*;
    use mandate_house_proxy::anthropic::{
        build_body, parse_response, AgentCall, AnthropicBackend, Transport,
    };
    use mandate_house_proxy::backend::BackendError;
    use std::sync::Mutex;

    const CALL: &str = r#"{"call":"propose","system":"rules","user":"moment","max_output":300,
        "tool":{"name":"submit","description":"d","input_schema":{"type":"object"}}}"#;
    const REPLY: &str = r#"{"content":[{"type":"text","text":"hi"},{"type":"tool_use","name":"submit","input":{"stance":"hold"}}],
        "usage":{"input_tokens":12,"output_tokens":34,"cache_read_input_tokens":560,"cache_creation_input_tokens":7}}"#;

    struct Fake(Mutex<Vec<String>>, &'static str);
    impl Transport for Fake {
        fn post(&self, body: &str) -> Result<String, BackendError> {
            self.0.lock().unwrap().push(body.to_owned());
            Ok(self.1.to_owned())
        }
    }

    #[test]
    fn body_caches_system_and_forces_the_tool() {
        let call: AgentCall = serde_json::from_str(CALL).unwrap();
        let b: serde_json::Value =
            serde_json::from_str(&build_body(Model::Sonnet, &call, 256).unwrap()).unwrap();
        assert_eq!(b["model"], "claude-sonnet-5-5");
        assert_eq!(b["max_tokens"], 256);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["tool_choice"]["name"], "submit");
        assert_eq!(b["messages"][0]["content"], "moment");
    }

    #[test]
    fn reply_gives_tool_input_and_usage() {
        let r = parse_response(REPLY).unwrap();
        assert_eq!(r.text, r#"{"stance":"hold"}"#);
        assert_eq!(
            (
                r.usage.input,
                r.usage.output,
                r.usage.cache_read,
                r.usage.cache_write
            ),
            (12, 34, 560, 7)
        );
        assert!(parse_response(r#"{"content":[{"type":"text","text":"x"}]}"#).is_err());
        assert!(parse_response("not json").is_err());
    }

    #[test]
    fn empty_replies_are_billed_and_then_stop_for_that_seat() {
        const EMPTY: &str = r#"{"stop_reason":"max_tokens","content":[{"type":"thinking"}],"usage":{"input_tokens":2000,"output_tokens":0}}"#;
        let fake = Arc::new(Fake(Mutex::new(vec![]), EMPTY));
        let p = HouseProxy::new(
            Config::default(),
            Arc::new(AnthropicBackend::new(fake.clone())),
        );
        let mut r = req("m", Bucket::HouseSeats);
        r.prompt = CALL.to_owned();
        let before = p.ledger().fund_remaining();
        for _ in 0..4 {
            let Outcome::Scripted { reason, .. } = p.call(&r) else {
                panic!("empty reply must fall back")
            };
            assert_eq!(reason, Denied::EmptyReply);
        }
        // Three billed calls, then the seat is cut off without calling the provider.
        assert_eq!(fake.0.lock().unwrap().len(), 3);
        assert!(p.ledger().fund_remaining() < before);
    }

    #[test]
    fn proxy_runs_end_to_end_over_a_fake_transport() {
        let fake = Arc::new(Fake(Mutex::new(vec![]), REPLY));
        let p = HouseProxy::new(
            Config::default(),
            Arc::new(AnthropicBackend::new(fake.clone())),
        );
        let mut r = req("m", Bucket::HouseSeats);
        r.prompt = CALL.to_owned();
        let Outcome::Model { text, cost_micros } = p.call(&r) else {
            panic!("expected model")
        };
        assert_eq!(text, r#"{"stance":"hold"}"#);
        assert!(cost_micros > 0);
        assert_eq!(fake.0.lock().unwrap().len(), 1);
        // A prompt that is not an agent request is a backend error, so it falls back and costs nothing.
        r.prompt = "plain text".into();
        assert!(matches!(
            p.call(&r),
            Outcome::Scripted {
                reason: Denied::BackendError,
                ..
            }
        ));
    }
}

mod https {
    use super::*;
    use mandate_house_proxy::anthropic::{AnthropicBackend, Transport};
    use mandate_house_proxy::https::HttpsTransport;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// One-shot HTTP stub: returns `status` and `body`, and hands back the raw request it saw.
    fn stub(status: u16, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/messages", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = vec![0u8; 16384];
            let n = s.read(&mut buf).unwrap();
            let resp = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            s.write_all(resp.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        (url, h)
    }

    fn key() -> ApiKey {
        std::env::set_var("MOE_TEST_KEY_HTTPS", "test-key-123");
        ApiKey::from_env("MOE_TEST_KEY_HTTPS").unwrap()
    }

    #[test]
    fn sends_auth_headers_and_returns_the_body() {
        let (url, seen) = stub(200, r#"{"ok":1}"#);
        let t = HttpsTransport::with_endpoint(key(), &url);
        assert_eq!(t.post("{}").unwrap(), r#"{"ok":1}"#);
        let req = seen.join().unwrap().to_ascii_lowercase();
        assert!(
            req.contains("x-api-key: test-key-123")
                && req.contains("anthropic-version: 2023-06-01")
        );
    }

    /// Serves `statuses` in order, one connection each; returns the number served.
    fn seq_stub(statuses: Vec<u16>) -> (String, std::thread::JoinHandle<usize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/messages", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            for (i, st) in statuses.iter().enumerate() {
                let (mut s, _) = l.accept().unwrap();
                let mut buf = vec![0u8; 16384];
                let _ = s.read(&mut buf).unwrap();
                let body = if *st == 200 { r#"{"ok":1}"# } else { "{}" };
                let resp = format!(
                    "HTTP/1.1 {st} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                s.write_all(resp.as_bytes()).unwrap();
                if i + 1 == statuses.len() {
                    return statuses.len();
                }
            }
            0
        });
        (url, h)
    }

    #[test]
    fn retries_rate_limits_then_succeeds_but_not_client_errors() {
        let (url, served) = seq_stub(vec![429, 503, 200]);
        let t = HttpsTransport::with_endpoint(key(), &url)
            .with_backoff(std::time::Duration::from_millis(1));
        assert_eq!(t.post("{}").unwrap(), r#"{"ok":1}"#);
        assert_eq!(served.join().unwrap(), 3);
        // A 400 is final: exactly one connection is used.
        let (url, served) = seq_stub(vec![400]);
        let t = HttpsTransport::with_endpoint(key(), &url)
            .with_backoff(std::time::Duration::from_millis(1));
        assert_eq!(t.post("{}").unwrap_err().0, "http status 400");
        assert_eq!(served.join().unwrap(), 1);
    }

    #[test]
    fn non_200_is_an_error_without_leaking_the_key() {
        let (url, _h) = stub(401, r#"{"error":"auth"}"#);
        let e = HttpsTransport::with_endpoint(key(), &url)
            .post("{}")
            .unwrap_err();
        assert_eq!(e.0, "http status 401");
        assert!(!format!("{:?}", HttpsTransport::with_endpoint(key(), &url)).contains("test-key"));
        // A dead endpoint also errors cleanly, so the proxy falls back to scripted.
        let t = HttpsTransport::with_endpoint(key(), "http://127.0.0.1:1/");
        let p = HouseProxy::new(Config::default(), Arc::new(AnthropicBackend::new(t)));
        let mut r = req("m", Bucket::HouseSeats);
        r.prompt = r#"{"system":"s","user":"u","tool":{"name":"t"}}"#.into();
        assert!(matches!(
            p.call(&r),
            Outcome::Scripted {
                reason: Denied::BackendError,
                ..
            }
        ));
    }
}

mod prod {
    use super::*;
    use mandate_house_proxy::prod::{load_snapshot, save_snapshot};

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("moe-house-{}-{name}", std::process::id()))
    }

    #[test]
    fn ledger_file_round_trips_and_missing_is_none() {
        let path = tmp("ledger.json");
        assert!(load_snapshot(&tmp("absent.json")).unwrap().is_none());
        let (p, _, _) = proxy(Config::default());
        p.call(&req("m", Bucket::HouseSeats));
        save_snapshot(&p.ledger().snapshot(), &path).unwrap();
        let (p2, _, _) = proxy(Config::default());
        let p2 = p2.restore(load_snapshot(&path).unwrap().unwrap());
        assert_eq!(
            p2.ledger().report().total_spent,
            p.ledger().report().total_spent
        );
        std::fs::write(&path, "not json").unwrap();
        assert!(load_snapshot(&path).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn persisting_proxy_saves_after_each_billed_call() {
        let path = tmp("auto.json");
        let (p, _, _) = proxy(Config::default());
        let p = p.persist_to(path.clone());
        p.call(&req("m", Bucket::HouseSeats));
        let saved = load_snapshot(&path).unwrap().unwrap();
        let (p2, _, _) = proxy(Config::default());
        assert_eq!(
            p2.restore(saved).ledger().report().total_spent,
            p.ledger().report().total_spent
        );
        let _ = std::fs::remove_file(path);
    }
}

mod operator {
    use super::*;
    use mandate_house_proxy::operator::{handle, is_internal, serve, OperatorConfig};
    use std::io::{Read, Write};
    use std::net::TcpStream;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef-op";

    fn cfg(tag: &str) -> OperatorConfig {
        let path = std::env::temp_dir().join(format!("moe-op-{}-{tag}", std::process::id()));
        std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        OperatorConfig::new("127.0.0.1:0".parse().unwrap(), &path).unwrap()
    }

    #[test]
    fn status_and_kill_need_the_token() {
        let (p, _, _) = proxy(Config::default());
        p.call(&req("m", Bucket::HouseSeats));
        let c = cfg("a");
        assert_eq!(handle(&p, &c, "GET", "/operator/status", None, b"").0, 401);
        assert_eq!(
            handle(&p, &c, "GET", "/operator/status", Some("wrong"), b"").0,
            401
        );
        let (code, body) = handle(&p, &c, "GET", "/operator/status", Some(TOKEN), b"");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(code, 200);
        assert_eq!(v["kill_switch"], false);
        assert_eq!(v["buckets"].as_array().unwrap().len(), 4);
        assert!(v["fund_remaining_micros"].as_u64().unwrap() < 100 * USD);
        assert!(v["day_spend_micros"].as_u64().unwrap() > 0);

        assert_eq!(
            handle(
                &p,
                &c,
                "POST",
                "/operator/kill",
                Some("wrong"),
                br#"{"on":true}"#
            )
            .0,
            401
        );
        assert!(!p.ledger().kill_switch());
        let (code, body) = handle(
            &p,
            &c,
            "POST",
            "/operator/kill",
            Some(TOKEN),
            br#"{"on":true}"#,
        );
        assert_eq!(code, 200);
        assert!(p.ledger().kill_switch() && body.contains(r#""kill_switch":true"#));
        assert!(matches!(
            p.call(&req("m", Bucket::HouseSeats)),
            Outcome::Scripted {
                reason: Denied::KillSwitch,
                ..
            }
        ));
        handle(
            &p,
            &c,
            "POST",
            "/operator/kill",
            Some(TOKEN),
            br#"{"on":false}"#,
        );
        assert!(!p.ledger().kill_switch());
    }

    #[test]
    fn bad_requests_are_rejected() {
        let (p, _, _) = proxy(Config::default());
        let c = cfg("b");
        for body in [
            &b"nope"[..],
            br#"{"on":"yes"}"#,
            br#"{"on":true,"x":1}"#,
            b"",
        ] {
            assert_eq!(
                handle(&p, &c, "POST", "/operator/kill", Some(TOKEN), body).0,
                400
            );
        }
        assert_eq!(
            handle(&p, &c, "DELETE", "/operator/kill", Some(TOKEN), b"").0,
            404
        );
    }

    #[test]
    fn config_refuses_public_addresses_short_tokens_and_open_files() {
        let dir = std::env::temp_dir();
        let good = dir.join(format!("moe-op-{}-good", std::process::id()));
        std::fs::write(&good, TOKEN).unwrap();
        assert!(OperatorConfig::new("8.8.8.8:7390".parse().unwrap(), &good).is_err());
        assert!(OperatorConfig::new("0.0.0.0:7390".parse().unwrap(), &good).is_err());
        assert!(is_internal("10.1.2.3".parse().unwrap()) && is_internal("::1".parse().unwrap()));
        assert!(!is_internal("93.184.216.34".parse().unwrap()));
        let short = dir.join(format!("moe-op-{}-short", std::process::id()));
        std::fs::write(&short, "short").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&short, std::fs::Permissions::from_mode(0o600)).unwrap();
            std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(
                OperatorConfig::new("127.0.0.1:0".parse().unwrap(), &good).is_err(),
                "world-readable"
            );
        }
        assert!(
            OperatorConfig::new("127.0.0.1:0".parse().unwrap(), &short).is_err(),
            "short token"
        );
        assert!(
            OperatorConfig::new("127.0.0.1:0".parse().unwrap(), &dir.join("absent-token")).is_err()
        );
    }

    #[test]
    fn token_can_come_from_the_environment() {
        let addr = "127.0.0.1:0".parse().unwrap();
        assert!(OperatorConfig::with_token(addr, TOKEN).is_ok());
        assert!(OperatorConfig::with_token(addr, "short").is_err());
        assert!(OperatorConfig::with_token("8.8.8.8:1".parse().unwrap(), TOKEN).is_err());
        std::env::set_var("MOE_OPERATOR_TOKEN", TOKEN);
        assert!(OperatorConfig::from_env().unwrap().is_some());
        std::env::set_var("MOE_OPERATOR_TOKEN", "short");
        assert!(OperatorConfig::from_env().is_err());
        std::env::remove_var("MOE_OPERATOR_TOKEN");
        assert!(OperatorConfig::from_env().unwrap().is_none());
    }

    fn http(addr: std::net::SocketAddr, raw: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn serves_over_a_real_socket() {
        let (p, _, _) = proxy(Config::default());
        let srv = serve(p.clone(), cfg("c")).unwrap();
        let a = srv.local_addr();
        assert!(
            http(a, "GET /operator/status HTTP/1.1\r\nhost: x\r\n\r\n").starts_with("HTTP/1.1 401")
        );
        let ok = http(
            a,
            &format!("GET /operator/status HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n\r\n"),
        );
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("fund_remaining_micros"));
        let body = r#"{"on":true}"#;
        let kill = http(
            a,
            &format!("POST /operator/kill HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
        );
        assert!(kill.starts_with("HTTP/1.1 200") && p.ledger().kill_switch());
    }
}
