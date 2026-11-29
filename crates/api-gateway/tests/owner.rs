//! Owner coaching routes: token header, plain 401s, size limits, no caching.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use mandate_types::services::MatchService;
use mandate_types::{Error, Event, MatchId, MatchState, Moment, Result, SeatId};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const TOKEN: &str = "good-token-1234";

#[derive(Default)]
struct Fake {
    said: Mutex<Vec<String>>,
}

impl MatchService for Fake {
    fn state(&self, _: &MatchId) -> Result<MatchState> {
        Err(Error::Internal("unused".into()))
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, _: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![])
    }
    fn owner_view(&self, id: &MatchId, token: &str) -> Result<String> {
        if token != TOKEN || id.0 != "us-1" {
            return Err(Error::Forbidden("token".into()));
        }
        Ok(json!({"seat":"red","reason":"hold the line"}).to_string())
    }
    fn owner_directive(&self, id: &MatchId, token: &str, text: &str) -> Result<()> {
        if token != TOKEN || id.0 != "us-1" {
            return Err(Error::Forbidden("token".into()));
        }
        self.said.lock().unwrap().push(text.into());
        Ok(())
    }
}

fn app(fake: Arc<Fake>) -> axum::Router {
    let st = AppState::new(
        Config::default(),
        Arc::new(MockVault),
        Arc::new(Outbox::default()),
    )
    .with_matches(fake);
    router(Arc::new(st))
}

async fn send(app: &axum::Router, r: Request<Body>) -> (StatusCode, header::HeaderMap, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let (p, b) = res.into_parts();
    let bytes = b.collect().await.unwrap().to_bytes();
    (
        p.status,
        p.headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn get(id: &str, token: Option<&str>) -> Request<Body> {
    let mut r = Request::get(format!("/v1/matches/{id}/owner"));
    if let Some(t) = token {
        r = r.header("x-owner-token", t);
    }
    r.body(Body::empty()).unwrap()
}

fn say(id: &str, token: Option<&str>, body: Value, origin: bool) -> Request<Body> {
    let mut r = Request::post(format!("/v1/matches/{id}/directive"))
        .header(header::CONTENT_TYPE, "application/json");
    if origin {
        r = r.header(header::ORIGIN, "https://mandateofearth.com");
    }
    if let Some(t) = token {
        r = r.header("x-owner-token", t);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

#[tokio::test]
async fn the_owner_reads_their_view_and_every_bad_token_looks_alike() {
    let app = app(Arc::new(Fake::default()));
    let (s, h, v) = send(&app, get("us-1", Some(TOKEN))).await;
    assert_eq!((s, v["seat"].as_str()), (StatusCode::OK, Some("red")));
    assert_eq!(h[header::CACHE_CONTROL], "no-store");
    // Missing, wrong, wrong match, too long, bad characters: all the same plain 401.
    let long = "x".repeat(500);
    for (id, t) in [
        ("us-1", None),
        ("us-1", Some("nope")),
        ("us-2", Some(TOKEN)),
        ("us-1", Some(long.as_str())),
        ("us-1", Some("")),
    ] {
        let (s, _, v) = send(&app, get(id, t)).await;
        assert_eq!(
            (s, v["error"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("unauthorized")),
            "{id} {t:?}"
        );
    }
    let (s, ..) = send(&app, get("bad%20id", Some(TOKEN))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn directives_are_one_line_authorised_and_origin_checked() {
    let fake = Arc::new(Fake::default());
    let app = app(fake.clone());
    let ok = say("us-1", Some(TOKEN), json!({"text":"  take Texas  "}), true);
    assert_eq!(send(&app, ok).await.0, StatusCode::ACCEPTED);
    assert_eq!(*fake.said.lock().unwrap(), vec!["take Texas".to_string()]);
    let bad_token = say("us-1", Some("nope"), json!({"text":"x"}), true);
    assert_eq!(send(&app, bad_token).await.0, StatusCode::UNAUTHORIZED);
    let no_origin = say("us-1", Some(TOKEN), json!({"text":"x"}), false);
    assert_eq!(send(&app, no_origin).await.0, StatusCode::FORBIDDEN);
    for bad in [
        json!({"text":""}),
        json!({"text":"   "}),
        json!({"text":"x".repeat(141)}),
        json!({"text":"x","extra":1}),
    ] {
        let r = say("us-1", Some(TOKEN), bad, true);
        assert_eq!(send(&app, r).await.0, StatusCode::BAD_REQUEST);
    }
    let edge = say("us-1", Some(TOKEN), json!({"text":"é".repeat(140)}), true);
    assert_eq!(send(&app, edge).await.0, StatusCode::ACCEPTED);
    assert_eq!(fake.said.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn the_routes_are_off_until_a_match_service_implements_them() {
    let st = AppState::new(
        Config::default(),
        Arc::new(MockVault),
        Arc::new(Outbox::default()),
    );
    let app = router(Arc::new(st));
    assert_eq!(
        send(&app, get("us-1", Some(TOKEN))).await.0,
        StatusCode::NOT_FOUND
    );
}
