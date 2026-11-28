//! Event stream tests: auth, validation, resume, per-player connection cap.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use mandate_types::services::MatchService;
use mandate_types::{Error, Event, MatchId, MatchState, Moment, Result, Season, SeatId};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const ORIGIN: &str = "https://mandateofearth.com";

struct Fake;
impl MatchService for Fake {
    fn state(&self, _: &MatchId) -> Result<MatchState> {
        Err(Error::Internal("unused".into()))
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, id: &MatchId, cursor: u64) -> Result<Vec<Event>> {
        if id.0 == "missing" {
            return Err(Error::NotFound("match".into()));
        }
        let all = [
            Event::SeasonStarted(id.clone(), Season(1)),
            Event::SeasonStarted(id.clone(), Season(2)),
            Event::MatchEnded(id.clone()),
        ];
        Ok(all.into_iter().skip(cursor as usize).collect())
    }
}

async fn setup() -> (axum::Router, String) {
    let outbox = Arc::new(Outbox::default());
    let cfg = Config {
        sse_poll_ms: 10,
        ..Config::default()
    };
    let st = AppState::new(cfg, Arc::new(MockVault), outbox.clone()).with_matches(Arc::new(Fake));
    let app = router(Arc::new(st));
    let post = |p: &str, b: String| {
        Request::post(p)
            .header(header::ORIGIN, ORIGIN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b))
            .unwrap()
    };
    app.clone()
        .oneshot(post(
            "/v1/auth/request",
            r#"{"email":"a@example.com"}"#.into(),
        ))
        .await
        .unwrap();
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let res = app
        .clone()
        .oneshot(post("/v1/auth/verify", format!(r#"{{"token":"{token}"}}"#)))
        .await
        .unwrap();
    let cookie = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    (app, cookie)
}

fn get(path: &str, cookie: &str, last: Option<&str>) -> Request<Body> {
    let mut r = Request::get(path).header(header::COOKIE, cookie);
    if let Some(l) = last {
        r = r.header("last-event-id", l);
    }
    r.body(Body::empty()).unwrap()
}

async fn read_all(res: axum::response::Response) -> String {
    let body = tokio::time::timeout(Duration::from_secs(5), res.into_body().collect())
        .await
        .expect("stream should end")
        .unwrap();
    String::from_utf8_lossy(&body.to_bytes()).into()
}

#[tokio::test]
async fn streams_events_in_order_and_ends_with_the_match() {
    let (app, c) = setup().await;
    let res = app
        .oneshot(get("/v1/matches/m1/events", &c, None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
    let text = read_all(res).await;
    let ids: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("id: "))
        .collect();
    assert_eq!(ids, ["1", "2", "3"]);
    assert!(text.contains("MatchEnded"));
}

#[tokio::test]
async fn resumes_after_last_event_id() {
    let (app, c) = setup().await;
    let text = read_all(
        app.oneshot(get("/v1/matches/m1/events", &c, Some("2")))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(text.lines().filter(|l| l.starts_with("id: ")).count(), 1);
    assert!(text.contains("id: 3"));
}

#[tokio::test]
async fn rejects_anonymous_bad_ids_bad_cursors_and_unknown_matches() {
    let (app, c) = setup().await;
    let s = |r| app.clone().oneshot(r);
    assert_eq!(
        s(Request::get("/v1/matches/m1/events")
            .body(Body::empty())
            .unwrap())
        .await
        .unwrap()
        .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        s(get("/v1/matches/bad.id/events", &c, None))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        s(get("/v1/matches/m1/events", &c, Some("-1")))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        s(get("/v1/matches/m1/events", &c, Some("x; DROP")))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        s(get("/v1/matches/missing/events", &c, None))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn caps_open_streams_per_player_and_frees_slots() {
    let cfg = Config {
        sse_poll_ms: 10,
        sse_per_player: 2,
        ..Config::default()
    };
    let outbox = Arc::new(Outbox::default());
    let app = router(Arc::new(
        AppState::new(cfg, Arc::new(MockVault), outbox.clone()).with_matches(Arc::new(Fake)),
    ));
    let post = |p: &str, b: String| {
        Request::post(p)
            .header(header::ORIGIN, ORIGIN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b))
            .unwrap()
    };
    app.clone()
        .oneshot(post(
            "/v1/auth/request",
            r#"{"email":"a@example.com"}"#.into(),
        ))
        .await
        .unwrap();
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let res = app
        .clone()
        .oneshot(post("/v1/auth/verify", format!(r#"{{"token":"{token}"}}"#)))
        .await
        .unwrap();
    let c = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    // Cursor 3 is past the end, so these streams stay open.
    let a = app
        .clone()
        .oneshot(get("/v1/matches/m1/events", &c, Some("3")))
        .await
        .unwrap();
    let b = app
        .clone()
        .oneshot(get("/v1/matches/m1/events", &c, Some("3")))
        .await
        .unwrap();
    let third = app
        .clone()
        .oneshot(get("/v1/matches/m1/events", &c, Some("3")))
        .await
        .unwrap();
    assert_eq!(third.status(), StatusCode::TOO_MANY_REQUESTS);
    drop(a);
    let again = app
        .clone()
        .oneshot(get("/v1/matches/m1/events", &c, Some("3")))
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    drop((b, again));
}
