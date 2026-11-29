//! The watcher logs start and end for play-now matches, which start outside a
//! room tick, the same as for scheduled rooms.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::house::ScriptedHouse;
use mandate_match_server::log::Signer;
use mandate_match_server::server::{Config, MatchServer};
use mandate_server::watch::Watcher;
use mandate_types::services::MatchService;
use mandate_types::{JoinRequest, PlayerId};

fn server() -> MatchServer {
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    MatchServer::new(
        Config::default(),
        BTreeMap::from([("us".to_string(), map)]),
        Arc::new(Tuning::default()),
        Arc::new(ScriptedHouse),
        Arc::new(Signer::from_seed([2; 32])),
    )
}

fn req() -> JoinRequest {
    JoinRequest {
        country: "us".into(),
        civ: "Gulf League".into(),
        charter: "Hold the coast.".into(),
        pledges: vec![],
        risk: 3,
        seat: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_play_now_match_gets_one_start_and_one_end() {
    let s = server();
    s.tick(1_000);
    let mut w = Watcher::default();
    assert!(
        w.step(&s).started.is_empty(),
        "nothing runs before play now"
    );
    let t = s.play_now(&PlayerId::new("ana"), &req()).unwrap();
    let (mut started, mut ended) = (Vec::new(), Vec::new());
    for _ in 0..20_000 {
        let step = w.step(&s);
        started.extend(step.started);
        ended.extend(step.ended);
        if !ended.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(started, vec![t.match_id.clone()]);
    assert_eq!(ended, vec![t.match_id.clone()]);
    for _ in 0..8 {
        assert_eq!(w.step(&s), Default::default(), "no second start or end");
    }
}
