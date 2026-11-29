//! Public match summary: only for ended matches, pledges never public, answers kept.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use mandate_types::services::MatchService;
use mandate_types::{
    Error, Event, MatchId, MatchState, Moment, Result, Season, SeasonOwners, SeatId, TerritoryId,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

#[derive(Default)]
struct Fake {
    replays: AtomicUsize,
}

impl MatchService for Fake {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        if id.0 == "gone" {
            return Err(Error::NotFound("match".into()));
        }
        Ok(MatchState {
            id: id.clone(),
            country: String::new(),
            season: Season(2),
            seats: vec![],
            owners: vec![],
            seasons: 2,
            ended: id.0 == "done",
            winner: None,
            path: None,
            blocs: vec![],
        })
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, _: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![])
    }
    fn replay_seasons(&self, _: &MatchId) -> Result<Vec<SeasonOwners>> {
        self.replays.fetch_add(1, Ordering::SeqCst);
        let owners = |n: &str| BTreeMap::from([(TerritoryId("tx".into()), SeatId::new(n))]);
        Ok(vec![
            SeasonOwners {
                season: 1,
                owners: owners("red"),
            },
            SeasonOwners {
                season: 2,
                owners: owners("blue"),
            },
        ])
    }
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

#[tokio::test]
async fn ended_matches_have_a_public_summary_that_is_kept_and_unfinished_ones_are_404() {
    let fake = Arc::new(Fake::default());
    let st = AppState::new(
        Config::default(),
        Arc::new(MockVault),
        Arc::new(Outbox::default()),
    )
    .with_matches(fake.clone());
    let app = router(Arc::new(st));
    let (s, v) = get(&app, "/v1/matches/done/summary").await;
    assert_eq!(s, StatusCode::OK);
    for k in ["turning_points", "score", "pledges", "swings"] {
        assert!(v[k].is_array(), "{k}");
    }
    assert_eq!(v["pledges"].as_array().unwrap().len(), 0);
    // A second read reuses the answer instead of replaying the log.
    assert_eq!(
        get(&app, "/v1/matches/done/summary").await.0,
        StatusCode::OK
    );
    assert_eq!(fake.replays.load(Ordering::SeqCst), 1);
    assert_eq!(
        get(&app, "/v1/matches/live-one/summary").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, "/v1/matches/gone/summary").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, "/v1/matches/bad%20id/summary").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn reads_are_rate_limited() {
    let st = AppState::new(
        Config::default(),
        Arc::new(MockVault),
        Arc::new(Outbox::default()),
    )
    .with_matches(Arc::new(Fake::default()));
    let app = router(Arc::new(st));
    let mut last = StatusCode::OK;
    for _ in 0..50 {
        last = get(&app, "/v1/matches/done/summary").await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}
