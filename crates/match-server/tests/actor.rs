//! Whole live matches on a paused clock: house fill, player windows,
//! deadlines, hostile answers, fairness and the signed log.

use std::sync::Arc;
use std::time::Duration;

use mandate_agents::persona::Persona;
use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::actor::{spawn, Pace, Setup};
use mandate_match_server::house::ScriptedHouse;
use mandate_match_server::live::Handle;
use mandate_match_server::log::{verify_replay, Record, Signer};
use mandate_match_server::rooms::{Charter, Occupant, Started};
use mandate_types::{Event, Happening, MatchId, MomentKind, PlayerId, SeatId};

fn map() -> Arc<Map> {
    Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap())
}

fn setup(players: usize) -> Setup {
    let mut seats: Vec<Occupant> = (0..players)
        .map(|i| {
            let c = Charter {
                civ: format!("Civ {i}"),
                charter: "Grow fast.".into(),
                pledges: vec!["keep_every_pact".into()],
                risk: 3,
            };
            Occupant::Player(PlayerId::new(format!("p{i}")), Some(c))
        })
        .collect();
    let house = [
        Persona::Opportunist,
        Persona::Connector,
        Persona::Steward,
        Persona::Scholar,
    ];
    seats.extend(house[..4 - players].iter().map(|p| Occupant::House(*p)));
    Setup {
        started: Started {
            id: MatchId::new("us-1800"),
            country: "us".into(),
            starts_at: 1_800,
            seed: 42,
            seats,
        },
        map: map(),
        tuning: Arc::new(Tuning::default()),
        house: Arc::new(ScriptedHouse),
        signer: Arc::new(Signer::from_seed([1; 32])),
        pace: Pace::LIVE,
        journal: None,
    }
}

async fn ended(h: &Handle) -> Record {
    for _ in 0..10_000 {
        if h.replay().is_ok() {
            let log = serde_json::from_str(&h.replay().unwrap()).unwrap();
            let key = Signer::from_seed([1; 32]).verifying_key();
            return verify_replay(&log, &key, map(), Arc::new(Tuning::default()))
                .unwrap()
                .0;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("match never ended");
}

/// Answer every moment for `seat` with `answer` after `delay`.
fn agent(h: Handle, seat: &str, answer: &'static str, delay: Duration) {
    let seat = SeatId::new(seat);
    tokio::spawn(async move {
        while h.replay().is_err() {
            if let Some(v) = h.moment(&seat) {
                tokio::time::sleep(delay).await;
                let text = if v.moment.kind == MomentKind::Respond {
                    r#"{"answers":[]}"#
                } else {
                    answer
                };
                let _ = h.answer(&seat, &v.moment, text);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

#[tokio::test(start_paused = true)]
async fn house_only_match_runs_to_a_signed_replayable_end() {
    let h = spawn(setup(0)).unwrap();
    let r = ended(&h).await;
    assert!(
        r.moments.len() >= 16,
        "four scheduled moments for four seats"
    );
    assert!(r
        .moments
        .iter()
        .filter(|m| m.round == "propose")
        .all(|m| m.source == "scripted" && m.cost_micros == 0));
    // Enough to re-evaluate the match later without this build.
    assert_eq!(r.tuning, Some(Tuning::default()));
    assert_eq!(r.standings.len(), 4);
    assert!(!r.build.is_empty());
    let ev = h.events_since(0);
    assert!(matches!(ev[0], Event::MatchStarting(_, 1_800)));
    assert!(matches!(ev.last(), Some(Event::MatchEnded(_))));
    assert!(
        !ev.iter().any(|e| matches!(e, Event::MomentOpened(_))),
        "house seats open no windows"
    );
    assert!(h.state().season.0 > 0);
}

#[tokio::test(start_paused = true)]
async fn silent_player_falls_back_and_never_stalls_the_match() {
    let h = spawn(setup(1)).unwrap();
    assert_eq!(h.seat_of(&PlayerId::new("p0")), Some(SeatId::new("red")));
    let started = tokio::time::Instant::now();
    let r = ended(&h).await;
    let red: Vec<_> = r.moments.iter().filter(|m| m.seat.0 == "red").collect();
    assert!(!red.is_empty() && red.iter().all(|m| m.source == "deadline"));
    let p = r.seats[0].player.as_deref().unwrap();
    assert!(
        p.starts_with('p') && !p.contains("p0"),
        "pseudonym, not the id"
    );
    // 40 seasons at 4 s plus up to 120 s per unwatched window (scheduled, threat and capital
    // windows: a silent seat under attack gets about 20), never more.
    assert!(started.elapsed() < Duration::from_secs(40 * 4 + 20 * 120 + 60));
}

#[tokio::test(start_paused = true)]
async fn answers_count_the_same_however_fast_they_arrive() {
    const POLICY: &str = r#"{"policy":{"weights":{"military":0.6,"invest":0.4},"reserve":0.1},
        "statement":"Red stands firm."}"#;
    let mut finals = Vec::new();
    for delay in [Duration::ZERO, Duration::from_secs(25)] {
        let h = spawn(setup(2)).unwrap();
        agent(h.clone(), "red", POLICY, delay);
        agent(h.clone(), "blue", "<<garbage>> {\"policy\": 7}", delay);
        let r = ended(&h).await;
        assert!(r
            .moments
            .iter()
            .any(|m| m.seat.0 == "red" && m.source == "player"));
        assert!(h.events_since(0).iter().any(
            |e| matches!(e, Event::Statement(_, s, t) if s.0 == "red" && t == "Red stands firm.")
        ));
        finals.push(r.engine.hashes.last().copied());
    }
    assert_eq!(
        finals[0], finals[1],
        "arrival time never changes the outcome"
    );
}

#[tokio::test(start_paused = true)]
async fn watchers_see_wars_attacks_and_standings() {
    const WAR: &str = r#"{"policy":{"weights":{"military":1.0},"war":{"declare_war_on":["blue"]}},
        "statement":"Red marches on Blue at dawn."}"#;
    let h = spawn(setup(1)).unwrap();
    agent(h.clone(), "red", WAR, Duration::ZERO);
    ended(&h).await;
    let news: Vec<_> = h
        .events_since(0)
        .into_iter()
        .filter_map(|e| match e {
            Event::Happened(_, _, n) => Some(n),
            _ => None,
        })
        .collect();
    assert!(
        news.iter()
            .any(|n| matches!(n, Happening::War { by, on } if by.0 == "red" && on.0 == "blue")),
        "the declaration reaches watchers"
    );
    assert!(news.iter().any(|n| matches!(n, Happening::Assault { .. })));
    let mut shocks = std::collections::BTreeMap::new();
    for e in h.events_since(0) {
        if let Event::Happened(_, s, Happening::Shock { .. }) = e {
            *shocks.entry(s.0).or_insert(0) += 1;
        }
    }
    assert!(
        shocks.values().all(|n| *n <= 2),
        "only the worst hazards: {shocks:?}"
    );
    let st = h.state();
    assert_eq!(st.blocs.len(), 4);
    assert!(st
        .blocs
        .iter()
        .all(|b| b.place >= 1 && b.progress.iter().all(|p| *p <= 1000)));
    assert_eq!(st.blocs.iter().filter(|b| b.place == 1).count(), 1);
    // The public feed carries it as tagged JSON the board can read.
    let json = serde_json::to_string(&news[0]).unwrap();
    assert!(json.starts_with(r#"{"type":""#), "{json}");
}

#[tokio::test(start_paused = true)]
async fn seats_and_blocs_name_who_plays_them() {
    let h = spawn(setup(1)).unwrap();
    let st = h.state();
    assert_eq!(st.seats[0].2.as_deref(), Some("Civ 0"));
    assert_eq!(st.seats[1].2.as_deref(), Some("Opportunist"));
    let json = serde_json::to_value(&st).unwrap();
    assert_eq!(
        json["seats"][0],
        serde_json::json!(["red", "PlayerMcp", "Civ 0"])
    );
    let r = ended(&h).await;
    let end = h.state();
    let b = &end.blocs;
    assert_eq!(
        (b[0].agent.as_deref(), b[0].persona.as_deref()),
        (Some("Civ 0"), None)
    );
    assert_eq!(
        (b[1].agent.as_deref(), b[1].persona.as_deref()),
        (None, Some("Opportunist"))
    );
    let j = serde_json::to_value(&b[1]).unwrap();
    assert_eq!(j["kind"], "house");
    assert_eq!(serde_json::to_value(&b[0]).unwrap()["kind"], "player");
    assert!(b
        .iter()
        .all(|x| !x.capital_name.is_empty() && x.land_pct <= 100));
    let held: u32 = b.iter().map(|x| x.regions).sum();
    assert!(held > 0 && held as usize <= end.owners.len());
    assert!(!r.seats.is_empty());
    // Old two-element rows still read, with no name.
    let old: mandate_types::MatchState = serde_json::from_value(serde_json::json!({
        "id": "us-1", "season": 1, "seats": [["red", "House"]], "owners": []
    }))
    .unwrap();
    assert_eq!(old.seats[0].2, None);
}
