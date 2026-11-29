//! Public spectator feed: no auth, public fields only, cursor paging, limits.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use mandate_types::services::MatchService;
use mandate_types::{
    Command, DraftSummary, Error, Event, MatchId, MatchState, Moment, Result, Season, SeatId,
    SeatKind, TerritoryId,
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
                season: Season(40),
                seats: vec![(SeatId::new("red"), SeatKind::PlayerMcp)],
                owners: vec![(TerritoryId::new("us-ca"), Some(SeatId::new("red")))],
                seasons: 40,
                ended: true,
                winner: Some(SeatId::new("red")),
                path: Some("dominion".into()),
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
            Event::DraftReady(
                id.clone(),
                SeatId::new("red"),
                DraftSummary {
                    brief: "secret plan".into(),
                    confidence: 60,
                    cards: vec![],
                },
            ),
            Event::CommanderPicked(
                id.clone(),
                SeatId::new("red"),
                Command::Order("secret".into()),
            ),
            Event::MatchEnded(id.clone()),
        ];
        Ok(all.into_iter().skip(cursor as usize).collect())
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
    assert_eq!(v["cursor"], 5, "seat-only events are skipped over");
    assert_eq!(v["events"].as_array().unwrap().len(), 3);
    assert!(
        !v.to_string().contains("secret"),
        "no Red Phone state for spectators"
    );
    assert_eq!(v["state"]["ended"], true);
    assert_eq!(v["state"]["winner"], "red");
    assert_eq!(v["state"]["path"], "dominion");
    assert_eq!(v["state"]["seasons"], 40);
    assert_eq!(v["state"]["owners"][0][0], "us-ca");
    assert_eq!(
        v["events"][1]["Statement"][2], "<b>hi</b>",
        "text passes through as data"
    );
    let (_, v) = get(&app, "/v1/matches/us-2/spectate?cursor=2").await;
    assert_eq!(
        (v["cursor"].as_u64(), v["events"].as_array().unwrap().len()),
        (Some(5), 1)
    );
    // Before it starts there is no state yet, only the start time.
    let (code, v) = get(&app, "/v1/matches/us-1/spectate").await;
    assert_eq!(code, StatusCode::OK);
    assert!(v["state"].is_null());
    assert_eq!(v["events"][0]["MatchStarting"][1], 1_800);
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
