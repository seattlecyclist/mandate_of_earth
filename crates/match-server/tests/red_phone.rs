//! Red Phone end to end: an agent drafts three plans every moment, a fake
//! player picks at one, orders at the next and stays silent after that, and
//! the signed replay records each call and the options not taken.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mandate_agents::persona::Persona;
use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::actor::{spawn, Pace, Setup};
use mandate_match_server::house::ScriptedHouse;
use mandate_match_server::live::Handle;
use mandate_match_server::log::{verify_replay, Record, Signer};
use mandate_match_server::rooms::{Charter, Occupant, Started};
use mandate_types::{Command, Draft, DraftOption, Event, MatchId, MomentKind, PlayerId, SeatId};

fn map() -> Arc<Map> {
    Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap())
}

fn setup() -> Setup {
    let c = Charter {
        civ: "Gulf League".into(),
        charter: "Hold the coast.".into(),
        pledges: vec![],
        risk: 3,
    };
    Setup {
        started: Started {
            id: MatchId::new("us-rp"),
            country: "us".into(),
            starts_at: 1_800,
            seed: 7,
            seats: vec![
                Occupant::Player(PlayerId::new("ana"), Some(c)),
                Occupant::House(Persona::Opportunist),
                Occupant::House(Persona::Connector),
                Occupant::House(Persona::Steward),
            ],
        },
        map: map(),
        tuning: Arc::new(Tuning::default()),
        house: Arc::new(ScriptedHouse),
        signer: Arc::new(Signer::from_seed([1; 32])),
        pace: Pace::LIVE,
        journal: None,
    }
}

fn plans() -> Draft {
    let opt = |s: &str| DraftOption {
        answer: format!(r#"{{"statement":"{s}"}}"#),
        label: s.into(),
        pitch: format!("Why {s}."),
    };
    Draft {
        options: vec![opt("Plan A"), opt("Plan B"), opt("Plan C")],
        brief: "Blue is massing on the border.".into(),
        confidence: 70,
    }
}

/// The seat's agent: drafts three plans as soon as a propose moment opens and
/// answers again once, following the player's order, if one arrives.
fn agent(h: Handle, views: Arc<Mutex<Vec<String>>>) {
    let red = SeatId::new("red");
    tokio::spawn(async move {
        let mut done: BTreeMap<(u32, bool), u8> = BTreeMap::new();
        while h.replay().is_err() {
            if let Some(v) = h.moment(&red) {
                let key = (v.moment.season.0, v.moment.kind == MomentKind::Respond);
                let step = done.entry(key).or_insert(0);
                if v.moment.kind == MomentKind::Respond {
                    if *step == 0 {
                        let _ = h.answer(&red, &v.moment, r#"{"answers":[]}"#);
                    }
                    *step = 1;
                } else if *step == 0 {
                    views.lock().unwrap().push(v.context.clone());
                    h.draft(&red, &v.moment, &plans()).unwrap();
                    *step = 1;
                } else if let Some(order) = v.commander.and_then(|c| c.order).filter(|_| *step == 1)
                {
                    let text = format!(r#"{{"statement":"Following orders: {order}"}}"#);
                    h.answer(&red, &v.moment, &text).unwrap();
                    *step = 2;
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

/// The player: on the 2nd propose moment picks option 1, on the 3rd sends an
/// order, and says nothing on the others. Returns the seasons of each.
fn player(h: Handle, calls: Arc<Mutex<Vec<(u32, &'static str)>>>) {
    let red = SeatId::new("red");
    tokio::spawn(async move {
        let mut seen = Vec::new();
        while h.replay().is_err() {
            // The live view polls, which marks the seat as watched.
            h.watching(&red);
            if let Some(v) = h.moment(&red).filter(|v| v.draft.is_some()) {
                let s = v.moment.season.0;
                if !seen.contains(&s) {
                    seen.push(s);
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    let call = match seen.len() {
                        2 => h.command(&red, &Command::Pick(1)).map(|_| "pick"),
                        3 => h
                            .command(&red, &Command::Order("Sue for peace".into()))
                            .map(|_| "order"),
                        _ => Ok("none"),
                    };
                    calls.lock().unwrap().push((s, call.unwrap()));
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
}

async fn ended(h: &Handle) -> Record {
    for _ in 0..10_000 {
        if let Ok(log) = h.replay() {
            let log = serde_json::from_str(&log).unwrap();
            let key = Signer::from_seed([1; 32]).verifying_key();
            return verify_replay(&log, &key, map(), Arc::new(Tuning::default()))
                .unwrap()
                .0;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("match never ended");
}

#[tokio::test(start_paused = true)]
async fn picks_orders_and_silence_are_played_and_recorded() {
    let h = spawn(setup()).unwrap();
    let (views, calls) = (Arc::default(), Arc::default());
    agent(h.clone(), Arc::clone(&views));
    player(h.clone(), Arc::clone(&calls));
    let r = ended(&h).await;
    let calls = calls.lock().unwrap().clone();
    assert!(calls.len() >= 4, "{calls:?}");
    let red: Vec<_> = r
        .moments
        .iter()
        .filter(|m| m.seat.0 == "red" && m.round == "propose")
        .collect();
    assert_eq!(red.len(), calls.len());
    for (m, (_, did)) in red.iter().zip(&calls) {
        let c = m.call.as_ref().expect("every red moment had a draft");
        assert_eq!(c.kind, *did);
        assert_eq!(c.options.len(), 3, "the options not taken are kept");
        assert_eq!(c.options[1].plan.statement, "Plan B");
        let expect = match *did {
            "pick" => "Plan B".to_string(),
            "order" => "Following orders: Sue for peace".to_string(),
            _ => "Plan A".to_string(),
        };
        assert_eq!(m.statement, expect, "{did}");
    }
    assert_eq!(red[1].call.as_ref().unwrap().pick, Some(1));
    assert_eq!(red[2].call.as_ref().unwrap().order, "Sue for peace");
    // The next window tells the player what their call did.
    let views = views.lock().unwrap().clone();
    assert!(views[2].contains("Your call: Plan B"), "{}", views[2]);
    assert!(views[3].contains("Your order: Sue for peace"));
    // Owner-only events were emitted for the seat.
    let ev = h.events_since(0);
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::DraftReady(_, s, _) if s.0 == "red")));
    assert_eq!(
        ev.iter()
            .filter(|e| matches!(e, Event::CommanderPicked(..)))
            .count(),
        2
    );
}
