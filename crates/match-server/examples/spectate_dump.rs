//! Record a whole live match on the real US map as the watch page's spectate
//! polls, one poll per season, for the board's demo feed
//! (`web/site/board/mock/spectate-us.json`, played at `/board/?match=demo&feed=mock`).
//!
//! `cargo run -p mandate-match-server --example spectate_dump -- <seed> > web/site/board/mock/spectate-us.json`

use std::sync::Arc;
use std::time::Duration;

use mandate_agents::persona::Persona;
use mandate_engine::{Map, Tuning};
use mandate_match_server::actor::{spawn, Pace, Setup};
use mandate_match_server::house::ScriptedHouse;
use mandate_match_server::log::Signer;
use mandate_match_server::rooms::{Charter, Occupant, Started};
use mandate_types::{Event, MapData, MatchId, MomentKind, PlayerId, SeatId};
use serde_json::json;

#[tokio::main(flavor = "current_thread", start_paused = true)]
async fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    let data: MapData =
        serde_json::from_str(&std::fs::read_to_string("data/maps/us.json").unwrap()).unwrap();
    let map = Arc::new(Map::load(&data).unwrap());
    let id = MatchId::new(format!("us-demo-{seed}"));
    let player = Occupant::Player(
        PlayerId::new("demo"),
        Some(Charter {
            civ: "Demo".into(),
            charter: "Push hard on the weakest neighbour.".into(),
            pledges: vec![],
            risk: 4,
        }),
    );
    let setup = Setup {
        started: Started {
            id: id.clone(),
            country: "us".into(),
            starts_at: 0,
            seed,
            seats: vec![
                player,
                Occupant::House(Persona::Opportunist),
                Occupant::House(Persona::Connector),
                Occupant::House(Persona::Scholar),
            ],
        },
        map,
        tuning: Arc::new(Tuning::default()),
        house: Arc::new(ScriptedHouse),
        signer: Arc::new(Signer::from_seed([3; 32])),
        pace: Pace {
            season: Duration::from_secs(4),
            player: Duration::from_secs(20),
            player_unwatched: Duration::from_secs(20),
            house: Duration::from_secs(5),
            ..Pace::LIVE
        },
        journal: None,
    };
    let h = spawn(setup).unwrap();
    // The player's agent: arm, then declare war on the strongest rival at each moment.
    let me = SeatId::new("red");
    let agent = h.clone();
    tokio::spawn(async move {
        while agent.replay().is_err() {
            if let Some(v) = agent.moment(&me) {
                tokio::time::sleep(Duration::from_secs(6)).await;
                let text = if v.moment.kind == MomentKind::Respond {
                    r#"{"answers":[]}"#.to_string()
                } else {
                    let rival = agent
                        .state()
                        .blocs
                        .iter()
                        .filter(|b| b.seat != me && b.alive)
                        .min_by_key(|b| b.place)
                        .map(|b| b.seat.0.clone())
                        .unwrap_or_else(|| "blue".into());
                    format!(
                        r#"{{"policy":{{"weights":{{"military":0.7,"invest":0.3}},"war":{{"declare_war_on":["{rival}"]}}}},
                        "statement":"We march on {rival}. Lay down your arms and you keep your homes."}}"#
                    )
                };
                let _ = agent.answer(&me, &v.moment, &text);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
    let (mut polls, mut cursor) = (Vec::new(), 0u64);
    loop {
        tokio::time::sleep(Duration::from_secs(4)).await;
        let events: Vec<Event> = h
            .events_since(cursor)
            .into_iter()
            .filter(|e| !matches!(e, Event::DraftReady(..) | Event::CommanderPicked(..)))
            .collect();
        let n = h.events_since(cursor).len() as u64;
        if n == 0 && h.replay().is_err() {
            continue;
        }
        cursor += n;
        let st = h.state();
        let done = st.ended && events.iter().any(|e| matches!(e, Event::MatchEnded(_)));
        // Owners as seat indices in region order, to keep the file small; the mock feed expands them.
        let o: Vec<i64> = st
            .owners
            .iter()
            .map(|(_, s)| {
                s.as_ref()
                    .and_then(|s| st.seats.iter().position(|(x, _, _)| x == s))
                    .map_or(-1, |i| i as i64)
            })
            .collect();
        let regions: Vec<String> = st.owners.iter().map(|(t, _)| t.0.clone()).collect();
        let mut state = serde_json::to_value(&st).unwrap();
        state.as_object_mut().unwrap().remove("owners");
        state["o"] = json!(o);
        polls.push((regions, json!({ "state": state, "events": events })));
        if done || polls.len() > 400 {
            break;
        }
    }
    let regions = polls.last().map(|p| p.0.clone()).unwrap_or_default();
    let polls: Vec<_> = polls.into_iter().map(|p| p.1).collect();
    println!(
        "{}",
        json!({
            "note": format!("Recorded by `cargo run -p mandate-match-server --example spectate_dump -- {seed}` on the real US map. Owners are seat indices per region (-1 unheld)."),
            "id": id.0,
            "regions": regions,
            "polls": polls,
        })
    );
}
