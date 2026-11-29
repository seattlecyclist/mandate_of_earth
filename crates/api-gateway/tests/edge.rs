//! End-to-end tests against the router, including hostile inputs.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox, SESSION_COOKIE};
use mandate_types::mocks::MockVault;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

const ORIGIN: &str = "https://mandateofearth.com";

struct Rig {
    app: axum::Router,
    outbox: Arc<Outbox>,
    clock: Arc<AtomicU64>,
}

fn rig_with(cfg: Config) -> Rig {
    let outbox = Arc::new(Outbox::default());
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let c = clock.clone();
    let st = AppState::with_clock(
        cfg,
        Arc::new(MockVault),
        outbox.clone(),
        Box::new(move || c.load(Ordering::SeqCst)),
    );
    Rig {
        app: router(Arc::new(st)),
        outbox,
        clock,
    }
}

fn rig() -> Rig {
    rig_with(Config::default())
}

fn post(path: &str, body: &str) -> Request<Body> {
    Request::post(path)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn call(r: &Rig, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let res = r.app.clone().oneshot(req).await.unwrap();
    let (p, b) = res.into_parts();
    (
        p.status,
        p.headers,
        String::from_utf8_lossy(&b.collect().await.unwrap().to_bytes()).into(),
    )
}

async fn sign_in(r: &Rig, email: &str) -> String {
    call(
        r,
        post("/v1/auth/request", &format!(r#"{{"email":"{email}"}}"#)),
    )
    .await;
    let token = r.outbox.0.lock().unwrap().last().unwrap().1.clone();
    let (s, h, _) = call(
        r,
        post("/v1/auth/verify", &format!(r#"{{"token":"{token}"}}"#)),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    h[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn full_sign_in_flow() {
    let r = rig();
    let cookie = sign_in(&r, "Mike@Example.com").await;
    assert_eq!(r.outbox.0.lock().unwrap()[0].0, "mike@example.com");
    let (s, _, body) = call(
        &r,
        Request::get("/v1/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(body.contains("\"player\":\"p_"));
    let out = Request::post("/v1/auth/logout")
        .header(header::ORIGIN, ORIGIN)
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, out).await.0, StatusCode::NO_CONTENT);
    let (s, ..) = call(
        &r,
        Request::get("/v1/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn session_cookie_is_locked_down() {
    let r = rig();
    call(&r, post("/v1/auth/request", r#"{"email":"a@example.com"}"#)).await;
    let token = r.outbox.0.lock().unwrap()[0].1.clone();
    let (_, h, _) = call(
        &r,
        post("/v1/auth/verify", &format!(r#"{{"token":"{token}"}}"#)),
    )
    .await;
    let c = h[header::SET_COOKIE].to_str().unwrap();
    assert!(c.starts_with(&format!("{SESSION_COOKIE}=")));
    for want in ["Secure", "HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(c.contains(want), "{want} missing in {c}");
    }
    assert!(!c.contains("Domain"));
}

#[tokio::test]
async fn login_token_is_single_use_and_expires() {
    let r = rig();
    call(&r, post("/v1/auth/request", r#"{"email":"a@example.com"}"#)).await;
    let token = r.outbox.0.lock().unwrap()[0].1.clone();
    let body = format!(r#"{{"token":"{token}"}}"#);
    assert_eq!(
        call(&r, post("/v1/auth/verify", &body)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call(&r, post("/v1/auth/verify", &body)).await.0,
        StatusCode::UNAUTHORIZED
    );

    call(&r, post("/v1/auth/request", r#"{"email":"b@example.com"}"#)).await;
    let token = r.outbox.0.lock().unwrap()[1].1.clone();
    r.clock.fetch_add(901, Ordering::SeqCst);
    let (s, ..) = call(
        &r,
        post("/v1/auth/verify", &format!(r#"{{"token":"{token}"}}"#)),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn sessions_expire() {
    let r = rig();
    let cookie = sign_in(&r, "a@example.com").await;
    r.clock.fetch_add(7 * 24 * 3600 + 1, Ordering::SeqCst);
    let (s, ..) = call(
        &r,
        Request::get("/v1/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn request_response_does_not_reveal_accounts() {
    let r = rig();
    let a = call(
        &r,
        post("/v1/auth/request", r#"{"email":"known@example.com"}"#),
    )
    .await;
    let b = call(
        &r,
        post("/v1/auth/request", r#"{"email":"stranger@example.com"}"#),
    )
    .await;
    // The only difference allowed is the random request handle, which every address gets.
    let shape = |s: &str| {
        let mut v: serde_json::Value = serde_json::from_str(s).unwrap();
        assert_eq!(v["request"].as_str().map(str::len), Some(43));
        v["request"] = serde_json::Value::Null;
        v
    };
    assert_eq!((a.0, shape(&a.2)), (b.0, shape(&b.2)));
}

#[tokio::test]
async fn hostile_inputs_are_rejected() {
    let r = rig();
    let no_origin = Request::post("/v1/auth/request")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"email":"a@example.com"}"#))
        .unwrap();
    assert_eq!(call(&r, no_origin).await.0, StatusCode::FORBIDDEN);
    let evil = Request::post("/v1/auth/request")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"email":"a@example.com"}"#))
        .unwrap();
    assert_eq!(call(&r, evil).await.0, StatusCode::FORBIDDEN);
    let form = Request::post("/v1/auth/request")
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(r#"{"email":"a@example.com"}"#))
        .unwrap();
    assert_eq!(call(&r, form).await.0, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    for body in [
        "not json",
        r#"{"email":"a@example.com","extra":1}"#,
        r#"{"email":"a@x.com\r\nBcc: e@x.com"}"#,
        r#"{"email":["a@example.com"]}"#,
        r#"{"token":"x"}"#,
    ] {
        assert_eq!(
            call(&r, post("/v1/auth/request", body)).await.0,
            StatusCode::BAD_REQUEST,
            "{body}"
        );
    }
    for token in ["short", &"!".repeat(43), "' OR 1=1 --"] {
        let (s, ..) = call(
            &r,
            post("/v1/auth/verify", &format!(r#"{{"token":"{token}"}}"#)),
        )
        .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    assert!(r.outbox.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn oversized_body_is_refused() {
    let r = rig();
    let big = format!(r#"{{"email":"{}@example.com"}}"#, "a".repeat(10_000));
    assert_eq!(
        call(&r, post("/v1/auth/request", &big)).await.0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
}

#[tokio::test]
async fn forged_or_garbage_cookies_are_unauthorized() {
    let r = rig();
    for c in [
        "",
        &format!("{SESSION_COOKIE}=garbage"),
        &format!("{SESSION_COOKIE}={}", "A".repeat(43)),
        "other=1",
    ] {
        let (s, ..) = call(
            &r,
            Request::get("/v1/me")
                .header(header::COOKIE, c)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{c}");
    }
}

#[tokio::test]
async fn login_requests_are_rate_limited_per_email_and_ip() {
    let r = rig();
    let mut last = StatusCode::OK;
    for _ in 0..4 {
        last = call(
            &r,
            post("/v1/auth/request", r#"{"email":"spam@example.com"}"#),
        )
        .await
        .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(r.outbox.0.lock().unwrap().len(), 3);

    let r = rig();
    let mut codes = vec![];
    for i in 0..12 {
        codes.push(
            call(
                &r,
                post(
                    "/v1/auth/request",
                    &format!(r#"{{"email":"u{i}@example.com"}}"#),
                ),
            )
            .await
            .0,
        );
    }
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == StatusCode::TOO_MANY_REQUESTS)
            .count(),
        2
    );
    let (s, h, _) = call(
        &r,
        post("/v1/auth/request", r#"{"email":"late@example.com"}"#),
    )
    .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert!(h.contains_key(header::RETRY_AFTER));
}

#[tokio::test]
async fn global_ip_limit_and_trusted_header() {
    let cfg = Config {
        ip_per_minute: 3,
        client_ip_header: Some("cf-connecting-ip".into()),
        ..Config::default()
    };
    let r = rig_with(cfg);
    let get = |ip: &str| {
        Request::get("/healthz")
            .header("cf-connecting-ip", ip)
            .body(Body::empty())
            .unwrap()
    };
    for _ in 0..3 {
        assert_eq!(call(&r, get("203.0.113.9")).await.0, StatusCode::OK);
    }
    assert_eq!(
        call(&r, get("203.0.113.9")).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(call(&r, get("203.0.113.10")).await.0, StatusCode::OK);
}

#[tokio::test]
async fn security_headers_on_every_response() {
    let r = rig();
    for req in [
        Request::get("/healthz").body(Body::empty()).unwrap(),
        Request::get("/nope").body(Body::empty()).unwrap(),
        post("/v1/auth/verify", "{}"),
    ] {
        let (_, h, _) = call(&r, req).await;
        for k in [
            "x-content-type-options",
            "x-frame-options",
            "content-security-policy",
            "strict-transport-security",
            "cache-control",
            "referrer-policy",
        ] {
            assert!(h.contains_key(k), "{k} missing");
        }
    }
}

#[tokio::test]
async fn one_ipv6_64_shares_a_single_limit_but_other_prefixes_are_unaffected() {
    let cfg = Config {
        ip_per_minute: 3,
        client_ip_header: Some("cf-connecting-ip".into()),
        ..Config::default()
    };
    let r = rig_with(cfg);
    let get = |ip: &str| {
        Request::get("/healthz")
            .header("cf-connecting-ip", ip)
            .body(Body::empty())
            .unwrap()
    };
    for i in 0..3 {
        assert_eq!(
            call(&r, get(&format!("2001:db8:1:2::{i:x}"))).await.0,
            StatusCode::OK
        );
    }
    // A new address in the same /64 is the same client.
    assert_eq!(
        call(&r, get("2001:db8:1:2:ffff::1")).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(call(&r, get("2001:db8:1:3::1")).await.0, StatusCode::OK);
}

#[tokio::test]
async fn passkey_challenges_are_capped_per_prefix_without_blocking_others() {
    let cfg = Config {
        client_ip_header: Some("cf-connecting-ip".into()),
        ip_per_minute: 1000,
        ..Config::default()
    };
    let r = rig_with(cfg);
    let begin = |ip: String| {
        Request::post("/v1/auth/passkey/begin")
            .header(header::ORIGIN, ORIGIN)
            .header(header::CONTENT_TYPE, "application/json")
            .header("cf-connecting-ip", ip)
            .body(Body::from("{}"))
            .unwrap()
    };
    let mut denied = 0;
    for i in 0..25 {
        if call(&r, begin(format!("2001:db8:9:9::{i:x}"))).await.0 == StatusCode::TOO_MANY_REQUESTS
        {
            denied += 1;
        }
    }
    assert_eq!(denied, 5);
    assert_eq!(
        call(&r, begin("2001:db8:a:a::1".into())).await.0,
        StatusCode::OK
    );
}
