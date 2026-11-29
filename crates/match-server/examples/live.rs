//! A full live room on a fast clock: one player's agent against three house
//! personas, printed as the event feed spectators see, then the signed log
//! verified and replayed. `cargo run -p mandate-match-server --example live`

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::actor::Pace;
use mandate_match_server::house::ScriptedHouse;
use mandate_match_server::log::{verify_replay, SignedLog, Signer};
use mandate_match_server::server::{Config, MatchServer};
use mandate_types::services::MatchService;
use mandate_types::{Event, JoinRequest, PlayerId};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    let pace = Pace {
        season: Duration::from_millis(5),
        player: Duration::from_millis(200),
        player_unwatched: Duration::from_millis(200),
        house: Duration::from_millis(200),
        ..Pace::FAST
    };
    let signer = Arc::new(Signer::from_seed([9; 32]));
    let s = MatchServer::new(
        Config {
            pace,
            ..Config::default()
        },
        BTreeMap::from([("us".to_string(), map.clone())]),
        Arc::new(Tuning::default()),
        Arc::new(ScriptedHouse),
        signer.clone(),
    );
    s.tick(1_000);
    let ana = PlayerId::new("ana");
    let req = JoinRequest {
        country: "us".into(),
        civ: "Gulf League".into(),
        charter: "Arm early and push on the weakest neighbour.".into(),
        pledges: vec!["keep_every_pact".into()],
        risk: 4,
        seat: None,
    };
    let t = s.join(&ana, &req).unwrap();
    println!(
        "ana joined {} as {} (starts at {})",
        t.match_id.0, t.seat.0, t.starts_at
    );
    s.tick(t.starts_at);
    let (id, seat) = (t.match_id.clone(), t.seat.clone());
    let mut cursor = 0;
    while s.replay(&id).is_err() {
        for e in s.events_since(&id, cursor).unwrap() {
            cursor += 1;
            match e {
                Event::Statement(_, who, text) => println!("  {} says: {text}", who.0),
                Event::TerritoryChanged(_, r, who) => {
                    println!("  {} now held by {:?}", r.0, who.map(|x| x.0))
                }
                Event::MomentOpened(m) => {
                    println!("season {}: moment opens for {}", m.season.0 + 1, m.seat.0)
                }
                Event::MatchEnded(_) => println!("match ended"),
                _ => {}
            }
        }
        if let Ok(Some(v)) = s.moment(&id, &seat) {
            let answer = r#"{"policy":{"weights":{"military":0.5,"invest":0.3,"fortify":0.2},"reserve":0.1},
                "statement":"The Gulf League keeps its word."}"#;
            println!(
                "  ana's agent answers {:?} moment, {}s left",
                v.moment.kind, v.moment.deadline_secs
            );
            s.answer(&id, &seat, &v.moment, answer).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let log: SignedLog = serde_json::from_str(&s.replay(&id).unwrap()).unwrap();
    let (r, state) = verify_replay(
        &log,
        &signer.verifying_key(),
        map,
        Arc::new(Tuning::default()),
    )
    .unwrap();
    let by: BTreeMap<&str, usize> = r.moments.iter().fold(BTreeMap::new(), |mut m, x| {
        *m.entry(x.source.as_str()).or_default() += 1;
        m
    });
    println!(
        "signed log verified: {} seasons replayed, final hash {:016x}",
        r.engine.hashes.len(),
        state.hash()
    );
    println!(
        "moments decided by: {by:?}; house fund spent: {} micro-dollars",
        r.moments.iter().map(|m| m.cost_micros).sum::<u64>()
    );
}
