//! Typed sign-in code: works from another browser than the emailed link, single use, attempt limited.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn post(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header(header::ORIGIN, "https://mandateofearth.com")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn call(app: &axum::Router, r: Request<Body>) -> (StatusCode, Option<String>, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let s = res.status();
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .map(|c| c.to_str().unwrap().split(';').next().unwrap().to_string());
    let b = res.into_body().collect().await.unwrap().to_bytes();
    (s, cookie, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn rig() -> (axum::Router, Arc<Outbox>) {
    let outbox = Arc::new(Outbox::default());
    let cfg = Config {
        ip_per_minute: 10_000,
        ..Config::default()
    };
    let st = AppState::new(cfg, Arc::new(MockVault), outbox.clone());
    (router(Arc::new(st)), outbox)
}

/// Ask for a link; returns (request handle, emailed code, emailed link token).
async fn ask(app: &axum::Router, out: &Outbox, email: &str) -> (String, String, String) {
    let (s, _, b) = call(app, post("/v1/auth/request", json!({"email": email}))).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let code = out.1.lock().unwrap().last().unwrap().clone();
    let token = out.0.lock().unwrap().last().unwrap().1.clone();
    (b["request"].as_str().unwrap().to_string(), code, token)
}

#[tokio::test]
async fn the_code_signs_in_the_browser_that_asked_and_kills_the_link() {
    let (app, out) = rig();
    let (request, code, token) = ask(&app, &out, "a@example.com").await;
    assert_eq!(code.len(), 6);
    let (s, cookie, b) = call(
        &app,
        post(
            "/v1/auth/verify-code",
            json!({"request": request, "code": code}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(b["player"].as_str().unwrap().starts_with("p_"));
    let me = Request::get("/v1/me")
        .header(header::COOKIE, cookie.unwrap())
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, me).await.0, StatusCode::OK);
    // Single use, and the emailed link is spent with it.
    let again = post(
        "/v1/auth/verify-code",
        json!({"request": request, "code": code}),
    );
    assert_eq!(call(&app, again).await.0, StatusCode::UNAUTHORIZED);
    let link = post("/v1/auth/verify", json!({"token": token}));
    assert_eq!(call(&app, link).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_link_still_works_and_kills_the_code() {
    let (app, out) = rig();
    let (request, code, token) = ask(&app, &out, "a@example.com").await;
    let link = post("/v1/auth/verify", json!({"token": token}));
    assert_eq!(call(&app, link).await.0, StatusCode::OK);
    let typed = post(
        "/v1/auth/verify-code",
        json!({"request": request, "code": code}),
    );
    assert_eq!(call(&app, typed).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn guessing_is_capped_per_request_and_malformed_input_is_refused() {
    let (app, out) = rig();
    let (request, code, _) = ask(&app, &out, "a@example.com").await;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..5 {
        let r = post(
            "/v1/auth/verify-code",
            json!({"request": request, "code": wrong}),
        );
        assert_eq!(call(&app, r).await.0, StatusCode::UNAUTHORIZED);
    }
    // Burned: even the right code no longer works.
    let r = post(
        "/v1/auth/verify-code",
        json!({"request": request, "code": code}),
    );
    assert_eq!(call(&app, r).await.0, StatusCode::UNAUTHORIZED);
    // A code from one request does not work with another request's handle.
    let (r1, _, _) = ask(&app, &out, "b@example.com").await;
    let (_, c2, _) = ask(&app, &out, "c@example.com").await;
    let r = post("/v1/auth/verify-code", json!({"request": r1, "code": c2}));
    assert_eq!(call(&app, r).await.0, StatusCode::UNAUTHORIZED);
    for bad in [
        json!({"request": request, "code": "12345"}),
        json!({"request": request, "code": "12345a"}),
        json!({"request": "short", "code": "123456"}),
    ] {
        assert_eq!(
            call(&app, post("/v1/auth/verify-code", bad)).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    let extra = json!({"request": request, "code": "123456", "x": 1});
    assert_eq!(
        call(&app, post("/v1/auth/verify-code", extra)).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn attempts_per_ip_are_limited() {
    let (app, out) = rig();
    let (request, _, _) = ask(&app, &out, "a@example.com").await;
    let mut last = StatusCode::OK;
    for _ in 0..40 {
        let r = post(
            "/v1/auth/verify-code",
            json!({"request": request, "code": "000000"}),
        );
        last = call(&app, r).await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}
