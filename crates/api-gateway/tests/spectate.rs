//! Public spectator feed: no auth, public fields only, cursor paging, limits.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use mandate_types::services::MatchService;
use mandate_types::{
    Command, Error, Event, MatchId, MatchState, Moment, Result, Season, SeatId, SeatKind,
    TerritoryId,
};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

struct Fake;
impl MatchService for Fake {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        match id.0.as_str() {
            "us-2" => Ok(MatchState {
                id: id.clone(),
                country: String::new(),
                season: Season(40),
                seats: vec![(
                    SeatId::new("red"),
                    SeatKind::PlayerMcp,
                    Some("Cascadia".into()),
                )],
                owners: vec![(TerritoryId::new("us-ca"), Some(SeatId::new("red")))],
                seasons: 40,
                ended: true,
                winner: Some(SeatId::new("red")),
                path: Some("dominion".into()),
                blocs: vec![],
            }),
            _ => Err(Error::NotFound("not started".into())),
        }
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, id: &MatchId, cursor: u64) -> Result<Vec<Event>> {
        if id.0 == "missing" {
            return Err(Error::NotFound("match".into()));
        }
        let all = [
            Event::MatchStarting(id.clone(), 1_800),
            Event::Statement(id.clone(), SeatId::new("red"), "<b>hi</b>".into()),
            Event::CommanderPicked(id.clone(), SeatId::new("red"), Command::Pick(1)),
            Event::MatchEnded(id.clone()),
        ];
        Ok(all.into_iter().skip(cursor as usize).collect())
    }
    fn history(&self, id: &MatchId) -> Result<Vec<MatchState>> {
        let end = self.state(id)?;
        Ok(vec![
            MatchState {
                season: Season(1),
                ended: false,
                ..end.clone()
            },
            end,
        ])
    }
}

fn app() -> axum::Router {
    let st = AppState::new(
        Config::default(),
        Arc::new(MockVault),
        Arc::new(Outbox::default()),
    )
    .with_matches(Arc::new(Fake));
    router(Arc::new(st))
}

async fn get(app: &axum::Router, path: &str) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let code = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (code, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn anyone_can_follow_a_match_without_signing_in() {
    let app = app();
    let (code, v) = get(&app, "/v1/matches/us-2/spectate").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(v["cursor"], 4);
    assert_eq!(
        v["events"].as_array().unwrap().len(),
        3,
        "owner-only events never shown"
    );
    assert_eq!(v["state"]["ended"], true);
    assert_eq!(v["state"]["winner"], "red");
    assert_eq!(v["state"]["path"], "dominion");
    assert_eq!(v["state"]["seasons"], 40);
    assert_eq!(v["state"]["owners"][0][0], "us-ca");
    assert_eq!(v["state"]["seats"][0][2], "Cascadia", "the seat's civ name");
    assert_eq!(
        v["events"][1]["Statement"][2], "<b>hi</b>",
        "text passes through as data"
    );
    let (_, v) = get(&app, "/v1/matches/us-2/spectate?cursor=2").await;
    assert_eq!(
        (v["cursor"].as_u64(), v["events"].as_array().unwrap().len()),
        (Some(4), 1)
    );
    // Before it starts there is no state yet, only the start time.
    let (code, v) = get(&app, "/v1/matches/us-1/spectate").await;
    assert_eq!(code, StatusCode::OK);
    assert!(v["state"].is_null());
    assert_eq!(v["events"][0]["MatchStarting"][1], 1_800);
}

#[tokio::test]
async fn ended_matches_send_their_season_history_on_request() {
    let app = app();
    let (_, v) = get(&app, "/v1/matches/us-2/spectate?history=1").await;
    let h = v["history"].as_array().unwrap();
    assert_eq!(h.len(), 2);
    assert_eq!(
        (h[0]["season"].as_u64(), h[1]["ended"].as_bool()),
        (Some(1), Some(true))
    );
    assert_eq!(v["cursor"], 4, "the feed is unchanged");
    for path in [
        "/v1/matches/us-2/spectate",
        "/v1/matches/us-2/spectate?cursor=2&history=1",
        "/v1/matches/us-1/spectate?history=1",
    ] {
        let (_, v) = get(&app, path).await;
        assert!(v.get("history").is_none(), "{path}");
    }
}

#[tokio::test]
async fn bad_ids_cursors_and_unknown_matches_are_refused() {
    let app = app();
    assert_eq!(
        get(&app, "/v1/matches/missing/spectate").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, "/v1/matches/a%20b/spectate").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(&app, "/v1/matches/us-2/spectate?cursor=x").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn polling_is_rate_limited_per_ip() {
    let app = app();
    let mut last = StatusCode::OK;
    for _ in 0..41 {
        last = get(&app, "/v1/matches/us-2/spectate").await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}
