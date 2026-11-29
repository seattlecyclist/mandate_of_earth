//! Muster Hall routes: public rooms, live and recent matches, private rooms by code.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use mandate_types::services::MatchService;
use mandate_types::{
    Error, Event, JoinRequest, LiveMatch, MatchId, MatchState, Moment, PlayerId, PrivateRoom,
    RecentMatch, Result, RoomKind, RoomState, RoomView, SeatFill, SeatId, SeatInfo, Ticket,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const ORIGIN: &str = "https://mandateofearth.com";
const CODE: &str = "7K2MQ9XHT4";

fn seat(colour: &str, name: Option<&str>) -> SeatInfo {
    SeatInfo {
        colour: colour.into(),
        kind: if name.is_some() {
            SeatFill::Player
        } else {
            SeatFill::Open
        },
        agent_name: name.map(Into::into),
        emblem: name.map(|_| "star".into()),
        mandate_line: None,
        regions: None,
    }
}

fn view(kind: RoomKind) -> RoomView {
    RoomView {
        room: MatchId::new("us-1"),
        country: "us".into(),
        kind,
        state: RoomState::Starting,
        starts_at: Some(1_700_000_060),
        closes_at: (kind == RoomKind::Private).then_some(1_700_001_800),
        match_id: None,
        host_name: (kind == RoomKind::Private).then(|| "Aurora".into()),
        seats: vec![seat("red", Some("Aurora")), seat("blue", None)],
    }
}

#[derive(Default)]
struct Fake {
    views: AtomicUsize,
    close_after: Mutex<Option<usize>>,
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
    fn room_views(&self) -> Result<Vec<RoomView>> {
        Ok(vec![view(RoomKind::Public)])
    }
    fn live_matches(&self) -> Result<Vec<LiveMatch>> {
        Ok(vec![LiveMatch {
            match_id: MatchId::new("us-9"),
            country: "us".into(),
            season: 3,
            seats: vec![SeatInfo {
                regions: Some(7),
                ..seat("red", Some("Aurora"))
            }],
        }])
    }
    fn recent_matches(&self, limit: usize) -> Result<Vec<RecentMatch>> {
        assert_eq!(limit, 20);
        Ok(vec![RecentMatch {
            match_id: MatchId::new("us-8"),
            country: "us".into(),
            ended_at: 1_700_000_000,
            winner_colour: Some("red".into()),
            path: Some("conquest".into()),
            season: 12,
            seats: vec![seat("red", Some("Aurora"))],
        }])
    }
    fn create_private(&self, host: &PlayerId, req: &JoinRequest) -> Result<PrivateRoom> {
        assert_eq!(req.country, "us");
        Ok(PrivateRoom {
            ticket: Ticket {
                match_id: MatchId::new("us-1"),
                seat: SeatId::new(req.seat.as_ref().map_or("red", |s| s.0.as_str())),
                starts_at: 0,
            },
            code: CODE.into(),
            view: RoomView {
                host_name: Some(format!("host-of-{}", host.0.len())),
                ..view(RoomKind::Private)
            },
        })
    }
    fn start_private(&self, host: &PlayerId) -> Result<()> {
        if host.0.is_empty() {
            Err(Error::Forbidden("not host".into()))
        } else {
            Ok(())
        }
    }
    fn private_view(&self, code: &str) -> Result<RoomView> {
        let n = self.views.fetch_add(1, Ordering::SeqCst);
        if code != CODE {
            return Err(Error::NotFound("unknown".into()));
        }
        if self.close_after.lock().unwrap().is_some_and(|c| n >= c) {
            return Err(Error::NotFound("closed".into()));
        }
        Ok(view(RoomKind::Private))
    }
}

struct Rig {
    app: axum::Router,
    cookie: String,
    fake: Arc<Fake>,
}

fn req(path: &str, body: Value, cookie: Option<&str>) -> Request<Body> {
    let mut r = Request::post(path)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

async fn get(app: &axum::Router, path: &str) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let s = res.status();
    let b = res.into_body().collect().await.unwrap().to_bytes();
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

async fn rig(cfg: Config) -> Rig {
    let outbox = Arc::new(Outbox::default());
    let fake = Arc::new(Fake::default());
    let st = AppState::new(cfg, Arc::new(MockVault), outbox.clone()).with_matches(fake.clone());
    let app = router(Arc::new(st));
    app.clone()
        .oneshot(req(
            "/v1/auth/request",
            json!({"email":"a@example.com"}),
            None,
        ))
        .await
        .unwrap();
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let res = app
        .clone()
        .oneshot(req("/v1/auth/verify", json!({"token": token}), None))
        .await
        .unwrap();
    let cookie = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    Rig { app, cookie, fake }
}

#[tokio::test]
async fn public_routes_need_no_sign_in_and_use_milliseconds() {
    let r = rig(Config::default()).await;
    let (s, rooms) = get(&r.app, "/v1/rooms").await;
    assert_eq!(s, StatusCode::OK);
    let room = &rooms["rooms"][0];
    assert_eq!(room["kind"], "public");
    assert_eq!(room["state"], "starting");
    assert_eq!(room["starts_at"], 1_700_000_060_000u64);
    assert_eq!(room["seats"][0]["agent_name"], "Aurora");
    assert_eq!(room["seats"][1]["kind"], "open");
    assert!(rooms["now"].as_u64().unwrap() > 1_000_000_000_000);
    let (_, live) = get(&r.app, "/v1/matches/live").await;
    assert_eq!(live[0]["seats"][0]["regions"], 7);
    let (_, recent) = get(&r.app, "/v1/matches/recent").await;
    assert_eq!(recent[0]["ended_at"], 1_700_000_000_000u64);
    assert_eq!(recent[0]["winner_colour"], "red");
}

#[tokio::test]
async fn private_rooms_are_created_and_started_by_a_signed_in_host() {
    let r = rig(Config::default()).await;
    let c = Some(r.cookie.as_str());
    let body = json!({"country":"us","colour":"blue"});
    let (s, _) = {
        let res = r
            .app
            .clone()
            .oneshot(req("/v1/rooms/private", body.clone(), None))
            .await
            .unwrap();
        (res.status(), ())
    };
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let res = r
        .app
        .clone()
        .oneshot(req("/v1/rooms/private", body, c))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let b: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(b["code"], CODE);
    assert_eq!(b["url"], format!("https://mandateofearth.com/r/{CODE}"));
    assert_eq!(b["closes_at"], 1_700_001_800_000u64);
    assert_eq!(b["room"]["kind"], "private");
    // Bad input is refused before the service sees it.
    for bad in [
        json!({"country":"US"}),
        json!({"country":"us","colour":"purple"}),
        json!({"country":"us","risk":9}),
        json!({"country":"us","admin":true}),
    ] {
        let res = r
            .app
            .clone()
            .oneshot(req("/v1/rooms/private", bad, c))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }
    let start = |cookie| req("/v1/rooms/private/start", json!({}), cookie);
    assert_eq!(
        r.app.clone().oneshot(start(None)).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        r.app.clone().oneshot(start(c)).await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn codes_are_checked_and_guessing_is_rate_limited() {
    let r = rig(Config::default()).await;
    let (s, v) = get(&r.app, &format!("/v1/r/{CODE}")).await;
    assert_eq!(
        (s, v["kind"].as_str(), v["host_name"].as_str()),
        (StatusCode::OK, Some("private"), Some("Aurora"))
    );
    // Wrong shape: answered without asking the service.
    let before = r.fake.views.load(Ordering::SeqCst);
    for bad in ["short", "0OIl1AAAAA", "7K2MQ9XHT4X", "7k2mq9xht4"] {
        let (s, v) = get(&r.app, &format!("/v1/r/{bad}")).await;
        assert_eq!(
            (s, v["error"].as_str()),
            (StatusCode::NOT_FOUND, Some("unknown"))
        );
    }
    assert_eq!(r.fake.views.load(Ordering::SeqCst), before);
    let (s, v) = get(&r.app, "/v1/r/AAAAAAAAAA").await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("unknown"))
    );
    *r.fake.close_after.lock().unwrap() = Some(0);
    let (s, v) = get(&r.app, &format!("/v1/r/{CODE}")).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("closed"))
    );
    // A guesser runs out of budget.
    let mut last = StatusCode::OK;
    for _ in 0..40 {
        last = get(&r.app, "/v1/r/AAAAAAAAAA").await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

async fn frames(app: &axum::Router, path: &str) -> Vec<Value> {
    let res = app
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let b = tokio::time::timeout(std::time::Duration::from_secs(5), res.into_body().collect())
        .await
        .unwrap()
        .unwrap()
        .to_bytes();
    String::from_utf8_lossy(&b)
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str(d.trim()).ok())
        .collect()
}

#[tokio::test]
async fn streams_send_snapshots_only_on_change_and_close_with_the_room() {
    let cfg = Config {
        sse_poll_ms: 250,
        sse_max_secs: 1,
        ..Config::default()
    };
    let r = rig(cfg).await;
    let f = frames(&r.app, "/v1/rooms/events").await;
    assert_eq!(f.len(), 1, "unchanged rooms are sent once: {f:?}");
    assert_eq!(f[0]["type"], "snapshot");
    assert_eq!(f[0]["rooms"][0]["seats"][0]["agent_name"], "Aurora");
    // The first read opens the stream; the room closes on the second.
    *r.fake.close_after.lock().unwrap() = Some(r.fake.views.load(Ordering::SeqCst) + 2);
    let f = frames(&r.app, &format!("/v1/r/{CODE}/events")).await;
    assert_eq!(f[0]["type"], "snapshot");
    assert_eq!(f[0]["room"]["host_name"], "Aurora");
    assert_eq!(f.last().unwrap()["type"], "closed");
}
