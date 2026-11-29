//! The agent name route: the signed-in player names their agent on the site.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::{MemoryWorld, MockVault};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn post(path: &str, body: Value, cookie: Option<&str>) -> Request<Body> {
    let mut r = Request::post(path)
        .header(header::ORIGIN, "https://mandateofearth.com")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

async fn send(app: &axum::Router, r: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let s = res.status();
    let b = res.into_body().collect().await.unwrap().to_bytes();
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

async fn signed_in(app: &axum::Router, outbox: &Outbox, email: &str) -> String {
    send(
        app,
        post("/v1/auth/request", json!({ "email": email }), None),
    )
    .await;
    let token = outbox.0.lock().unwrap().last().unwrap().1.clone();
    let res = app
        .clone()
        .oneshot(post("/v1/auth/verify", json!({ "token": token }), None))
        .await
        .unwrap();
    res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

async fn me(app: &axum::Router, cookie: &str) -> Value {
    let r = Request::get("/v1/me")
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    send(app, r).await.1
}

#[tokio::test]
async fn a_player_names_their_agent_and_the_rules_hold() {
    let outbox = Arc::new(Outbox::default());
    let st = AppState::new(Config::default(), Arc::new(MockVault), outbox.clone())
        .with_world(Arc::new(MemoryWorld::default()));
    let app = router(Arc::new(st));
    // Signed out: refused.
    let (s, _) = send(
        &app,
        post("/v1/me/agent", json!({"name": "Tidewater"}), None),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let a = signed_in(&app, &outbox, "a@example.com").await;
    assert_eq!(me(&app, &a).await["agent"], Value::Null);
    // First name: saved with a default look, shown by /v1/me.
    let (s, v) = send(
        &app,
        post("/v1/me/agent", json!({"name": " Tidewater "}), Some(&a)),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["agent"]["name"], "Tidewater");
    assert_eq!(me(&app, &a).await["agent"]["emblem"], "star");
    // Look changes alone are free; the rule message comes back, never the input.
    let look = json!({"name": "Tidewater", "color": "#1F6FEB", "emblem": "wave"});
    let (s, v) = send(&app, post("/v1/me/agent", look, Some(&a))).await;
    assert_eq!(
        (s, v["agent"]["color"].clone()),
        (StatusCode::OK, json!("#1f6feb"))
    );
    let (s, v) = send(
        &app,
        post("/v1/me/agent", json!({"name": "a@b.com"}), Some(&a)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(!v.to_string().contains("a@b.com"), "{v}");
    let (s, _) = send(
        &app,
        post(
            "/v1/me/agent",
            json!({"name": "Ok", "emblem": "skull"}),
            Some(&a),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // Another player can't take it in another case or with look-alike digits.
    let b = signed_in(&app, &outbox, "b@example.com").await;
    let (s, v) = send(
        &app,
        post("/v1/me/agent", json!({"name": "T1DEWATER"}), Some(&b)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["reason"].as_str().unwrap().contains("taken"), "{v}");
    // One real change, then the daily limit.
    let (s, _) = send(
        &app,
        post("/v1/me/agent", json!({"name": "Delta Line"}), Some(&a)),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = send(
        &app,
        post("/v1/me/agent", json!({"name": "Marsh"}), Some(&a)),
    )
    .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert!(v["reason"].as_str().unwrap().contains("once a day"), "{v}");
    assert_eq!(me(&app, &a).await["agent"]["name"], "Delta Line");
}
