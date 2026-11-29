//! The server end to end through the MatchService and SeatAllocator traits.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::house::ScriptedHouse;
use mandate_match_server::log::{Record, SignedLog, Signer};
use mandate_match_server::server::{Config, MatchServer};
use mandate_match_server::store::MemoryStore;
use mandate_social_gateway::invite::SeatAllocator;
use mandate_types::services::MatchService;
use mandate_types::{Error, Event, JoinRequest, MatchId, PlayerId, SeatId};

fn server(cfg: Config) -> MatchServer {
    let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
    MatchServer::new(
        cfg,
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

async fn wait_end(s: &MatchServer, id: &MatchId) -> String {
    for _ in 0..2_000 {
        if let Ok(log) = s.replay(id) {
            return log;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("no end")
}

#[tokio::test(start_paused = true)]
async fn a_player_joins_plays_through_the_service_and_gets_a_replay() {
    let store = Arc::new(MemoryStore::default());
    let s = server(Config::default()).with_store(store.clone());
    assert!(s.tick(1_000).is_empty());
    let room = s.rooms().unwrap()[0].clone();
    let ana = PlayerId::new("ana");
    let t = s.join(&ana, &req()).unwrap();
    assert_eq!(t.match_id, room.match_id);
    // An invited friend takes a house seat; the inviter's next room is this one.
    let friend = PlayerId::new("friend");
    assert_eq!(s.next_room(&ana).unwrap(), Some(room.match_id.0.clone()));
    let fseat = s.seat_guest(&room.match_id.0, &friend).unwrap().unwrap();
    assert_eq!(
        s.seat_of(&t.match_id, &friend).unwrap(),
        Some(fseat.clone())
    );
    // Before start, the room's feed already holds its starting event, and a
    // cursor taken now still lines up with the live match's feed.
    let early = s.events_since(&t.match_id, 0).unwrap();
    assert!(matches!(early[..], [Event::MatchStarting(_, at)] if at == t.starts_at));
    assert!(s.events_since(&t.match_id, 1).unwrap().is_empty());
    assert!(matches!(
        s.events_since(&MatchId::new("us-0"), 0),
        Err(Error::NotFound(_))
    ));
    assert_eq!(s.tick(1_800), vec![t.match_id.clone()]);
    assert_eq!(s.events_since(&t.match_id, 0).unwrap()[0], early[0]);
    assert!(s
        .seat_guest(&room.match_id.0, &PlayerId::new("late"))
        .unwrap()
        .is_none());
    let seat = s.seat_of(&t.match_id, &ana).unwrap().unwrap();
    assert_eq!(seat, t.seat);
    assert_eq!(s.seat_of(&t.match_id, &PlayerId::new("eve")).unwrap(), None);
    // Play every moment as Ana's agent would, through the trait.
    let svc: Arc<dyn MatchService + Send + Sync> = Arc::new(s.clone());
    let (id, my) = (t.match_id.clone(), seat.clone());
    tokio::spawn(async move {
        loop {
            if svc.replay(&id).is_ok() {
                break;
            }
            if let Ok(Some(v)) = svc.moment(&id, &my) {
                let _ = svc.directive(&id, &my, "keep calm");
                let _ = svc.answer(
                    &id,
                    &my,
                    &v.moment,
                    r#"{"policy":{"weights":{"care":1}},"statement":"Calm."}"#,
                );
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    let log = wait_end(&s, &t.match_id).await;
    assert!(log.contains("\"sig\""));
    let end = s.state(&t.match_id).unwrap();
    assert!(end.ended && end.winner.is_some() && end.path.is_some());
    assert_eq!(end.country, "us");
    assert_eq!(end.seasons, Tuning::default().seasons);
    // Per-season owners for views that can't run the engine: one entry per
    // season, every region held by a seat of this match.
    let seasons = s.replay_seasons(&t.match_id).unwrap();
    let signed: SignedLog = serde_json::from_str(&log).unwrap();
    let record: Record = serde_json::from_str(&signed.body).unwrap();
    assert_eq!(seasons.len(), record.engine.hashes.len());
    let seats: Vec<_> = record.seats.iter().map(|r| r.seat.clone()).collect();
    assert!(seasons
        .iter()
        .enumerate()
        .all(|(i, x)| x.season == i as u32 + 1
            && x.owners.len() == 48
            && x.owners.values().all(|o| seats.contains(o))));
    assert_eq!(s.replay_seasons(&t.match_id).unwrap(), seasons, "cached");
    assert!(s.replay_seasons(&MatchId::new("nope")).is_err());
    let ev = s.events_since(&t.match_id, 0).unwrap();
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::MomentOpened(m) if m.seat == seat)));
    assert!(matches!(ev.last(), Some(Event::MatchEnded(_))));
    assert!(matches!(
        s.state(&MatchId::new("nope")),
        Err(Error::NotFound(_))
    ));
    // The private cross-match link is saved beside the log, never in it.
    let mut links = Vec::new();
    for _ in 0..50 {
        s.tick(10_000_000);
        links = store.links(&t.match_id);
        if !links.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let signer = Signer::from_seed([2; 32]);
    let ana_link = (
        signer.pseudonym(&t.match_id, "ana"),
        signer.player_key("ana"),
    );
    assert!(links.contains(&ana_link), "{links:?}");
    assert!(record
        .seats
        .iter()
        .any(|r| r.player.as_ref() == Some(&ana_link.0)));
    assert!(
        !log.contains(&ana_link.1),
        "player key leaked into the replay"
    );
}

#[tokio::test(start_paused = true)]
async fn empty_rooms_are_skipped_and_ended_matches_are_evicted() {
    let s = server(Config::default());
    s.tick(1_000);
    assert!(s.tick(1_800).is_empty(), "nobody joined, nothing runs");
    let store = Arc::new(MemoryStore::default());
    let s = server(Config {
        run_empty: true,
        keep_ended: 1,
        ..Config::default()
    })
    .with_store(store.clone());
    s.tick(1_000);
    let a = s.tick(1_800);
    let b = s.tick(3_600);
    assert_eq!((a.len(), b.len()), (1, 1));
    wait_end(&s, &a[0]).await;
    wait_end(&s, &b[0]).await;
    // Saves run on blocking threads, which paused time does not wait for, and
    // finish in any order; whichever match's log is stored first is evicted.
    let gone = |s: &MatchServer| {
        [&a[0], &b[0]]
            .into_iter()
            .filter(|id| s.moment(id, &SeatId::new("red")).is_err())
            .count()
    };
    for _ in 0..2_000 {
        s.tick(3_601);
        if gone(&s) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        gone(&s),
        1,
        "one ended match evicted once both logs are stored"
    );
    for id in [&a[0], &b[0]] {
        assert!(
            s.replay(id).is_ok(),
            "replays come from memory or the store"
        );
    }
    // Watch links outlive eviction and restarts: the public archive keeps the
    // final state and the spectator feed.
    let fresh = server(Config::default()).with_store(store.clone());
    for srv in [&s, &fresh] {
        for id in [&a[0], &b[0]] {
            let st = srv.state(id).unwrap();
            assert!(st.ended && st.winner.is_some(), "final state");
            let ev = srv.events_since(id, 0).unwrap();
            assert!(matches!(ev.last(), Some(Event::MatchEnded(_))));
            assert!(ev.iter().any(|e| matches!(e, Event::SeasonStarted(..))));
            assert!(!ev
                .iter()
                .any(|e| matches!(e, Event::DraftReady(..) | Event::CommanderPicked(..))));
            let n = ev.len() as u64;
            assert_eq!(srv.events_since(id, n - 1).unwrap().len(), 1);
            assert!(srv.events_since(id, u64::MAX).unwrap().is_empty());
            // Season by season for the replay board, ending on the final state.
            let h = srv.history(id).unwrap();
            assert!(!h.is_empty() && h.len() as u32 == st.season.0);
            assert_eq!(h.last().unwrap(), &st);
            assert!(h
                .iter()
                .enumerate()
                .all(|(i, s)| s.season.0 == i as u32 + 1));
            assert!(h[..h.len() - 1].iter().all(|s| !s.ended));
        }
    }
    let nobody = MatchId::new("us-nope");
    assert!(matches!(fresh.state(&nobody), Err(Error::NotFound(_))));
    assert!(matches!(
        fresh.events_since(&nobody, 0),
        Err(Error::NotFound(_))
    ));
    let capped = server(Config {
        run_empty: true,
        max_live: 0,
        ..Config::default()
    });
    capped.tick(1_000);
    capped.join(&PlayerId::new("ana"), &req()).unwrap();
    let started = capped.tick(1_800);
    assert_eq!(
        started.len(),
        1,
        "a room with players starts even at the cap"
    );
    assert!(
        capped.tick(3_600).is_empty(),
        "house-only rooms wait for room under the cap"
    );
}

#[test]
fn the_world_lists_every_country_with_nobody_holding_it_yet() {
    let s = server(Config::default());
    let w = s.world(None).unwrap();
    assert_eq!(w.countries.len(), 1);
    let us = &w.countries[0];
    assert_eq!(us.id, "us");
    assert!(us.population > 0);
    assert!(us.holder.is_none() && us.shares.is_empty());
    assert!(w.dominance.is_empty() && w.civs.is_empty() && w.you.is_none());
}

/// A fresh process serves players before its first tick: ids and start times
/// must still come from the real clock, or they repeat after a restart.
#[tokio::test(start_paused = true)]
async fn calls_before_the_first_tick_use_the_real_clock() {
    let s = server(Config::default());
    let t = s.play_now(&PlayerId::new("ana"), &req()).unwrap();
    let j = s.join(&PlayerId::new("bo"), &req()).unwrap();
    for id in [&t.match_id.0, &j.match_id.0] {
        assert!(!id.contains("-0-"), "{id}");
    }
    let year_2020 = 1_577_836_800;
    assert!(t.starts_at > year_2020 && j.starts_at > year_2020);
}

#[tokio::test(start_paused = true)]
async fn play_now_starts_at_once_and_is_capped() {
    let s = server(Config {
        max_instant: 1,
        ..Config::default()
    });
    s.tick(1_000);
    let (ana, bo) = (PlayerId::new("ana"), PlayerId::new("bo"));
    let t = s.play_now(&ana, &req()).unwrap();
    assert_eq!(t.starts_at, 1_000);
    assert!(s.state(&t.match_id).is_ok(), "running without a tick");
    assert_eq!(s.running(), vec![t.match_id.clone()], "listed as running");
    assert_eq!(s.seat_of(&t.match_id, &ana).unwrap(), Some(t.seat.clone()));
    let again = s.play_now(&ana, &req()).unwrap();
    assert_eq!(again, t, "asking again rejoins the running match");
    assert!(matches!(s.play_now(&bo, &req()), Err(Error::Limit(_))));
    // Scheduled rooms are unaffected and still open to Bo.
    assert_ne!(s.join(&bo, &req()).unwrap().match_id, t.match_id);
    wait_end(&s, &t.match_id).await;
    assert!(s.running().is_empty(), "an ended match is not running");
    assert!(
        s.play_now(&bo, &req()).is_ok(),
        "a slot frees when a match ends"
    );
}

#[tokio::test(start_paused = true)]
async fn an_ended_match_records_its_influence_once_its_log_is_saved() {
    use mandate_types::services::WorldStore;
    let world = Arc::new(mandate_types::mocks::MemoryWorld::default());
    let s = server(Config {
        run_empty: true,
        ..Config::default()
    })
    .with_world(world.clone());
    s.tick(1_000);
    let id = s.tick(1_800).remove(0);
    let log = wait_end(&s, &id).await;
    let signed: SignedLog = serde_json::from_str(&log).unwrap();
    let record: Record = serde_json::from_str(&signed.body).unwrap();
    assert!(
        record.seats.iter().all(|r| r.civ.is_some()),
        "house seats play as their persona"
    );
    let era = mandate_types::Era::at(record.started_at).id;
    for _ in 0..2_000 {
        s.tick(3_601);
        if !world.tallies(&era).unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let t = world.tallies(&era).unwrap();
    assert_eq!((t.len(), t[0].matches, t[0].country.as_str()), (1, 1, "us"));
    let total: u32 = t[0].shares.iter().map(|s| s.share_permille).sum();
    assert!((996..=1004).contains(&total), "{total}");
}

#[tokio::test(start_paused = true)]
async fn red_phone_calls_reach_the_seats_open_moment() {
    use mandate_types::{Command, Draft, DraftOption};
    let s = server(Config::default());
    s.tick(1_000);
    let ana = PlayerId::new("ana");
    let t = s.play_now(&ana, &req()).unwrap();
    let view = loop {
        if let Some(v) = s.moment(&t.match_id, &t.seat).unwrap() {
            break v;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let opt = |x: &str| DraftOption {
        answer: format!(r#"{{"statement":"{x}"}}"#),
        label: x.into(),
        pitch: String::new(),
    };
    let d = Draft {
        options: vec![opt("A"), opt("B")],
        brief: "Two roads.".into(),
        confidence: 60,
    };
    s.draft(&t.match_id, &t.seat, &view.moment, &d).unwrap();
    s.command(&t.match_id, &t.seat, &Command::Pick(1)).unwrap();
    let v = s.moment(&t.match_id, &t.seat).unwrap().unwrap();
    assert_eq!(v.commander.unwrap().pick, Some(1));
    assert!(matches!(
        s.command(&MatchId::new("us-0"), &t.seat, &Command::Pick(0)),
        Err(Error::NotFound(_))
    ));
}

/// Knows one saved agent: ana is "Cascadia", emblem "orca".
struct Names;
impl mandate_types::services::WorldStore for Names {
    fn record_match(&self, _: &mandate_types::MatchInfluence) -> mandate_types::Result<()> {
        Ok(())
    }
    fn tallies(&self, _: &str) -> mandate_types::Result<Vec<mandate_types::CountryTally>> {
        Ok(vec![])
    }
    fn save_civ(
        &self,
        _: &PlayerId,
        _: &str,
        _: &mandate_types::CivLook,
    ) -> mandate_types::Result<()> {
        Ok(())
    }
    fn civ_of(&self, p: &PlayerId) -> mandate_types::Result<Option<String>> {
        Ok((p.0 == "ana").then(|| "Cascadia".to_string()))
    }
    fn owner_of(&self, _: &str) -> mandate_types::Result<Option<PlayerId>> {
        Ok(None)
    }
    fn looks(
        &self,
        names: &[String],
    ) -> mandate_types::Result<BTreeMap<String, mandate_types::CivLook>> {
        Ok(names
            .iter()
            .filter(|n| *n == "Cascadia")
            .map(|n| {
                let look = mandate_types::CivLook {
                    color: "#336699".into(),
                    emblem: "orca".into(),
                };
                (n.clone(), look)
            })
            .collect())
    }
}

#[tokio::test(start_paused = true)]
async fn friends_play_a_private_room_and_it_shows_live_then_in_results() {
    use mandate_types::{RoomState, SeatFill};
    let s = server(Config::default()).with_world(Arc::new(Names));
    s.tick(1_000);
    let (ana, bo) = (PlayerId::new("ana"), PlayerId::new("bo"));
    // No civ given: the saved agent name and its emblem are used.
    let saved = JoinRequest {
        civ: String::new(),
        ..req()
    };
    let pr = s.create_private(&ana, &saved).unwrap();
    assert_eq!(pr.view.host_name.as_deref(), Some("Cascadia"));
    // Looks come from Postgres off the request path: none yet, then the next
    // tick fetches them on a blocking thread.
    assert_eq!(pr.view.seats[0].emblem, None);
    let mut emblem = None;
    for _ in 0..2_000 {
        s.tick(1_000);
        emblem = s.private_view(&pr.code).unwrap().seats[0].emblem.clone();
        if emblem.is_some() {
            break;
        }
        tokio::task::yield_now().await;
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(emblem.as_deref(), Some("orca"));
    assert!(
        matches!(s.create_private(&bo, &saved), Err(Error::Invalid(_))),
        "no saved name and none given"
    );
    let t = s.join_code(&bo, &pr.code, &req()).unwrap();
    assert_eq!(t.match_id, pr.ticket.match_id);
    assert!(s.room_views().unwrap().iter().all(|r| r.room != t.match_id));
    assert!(matches!(s.start_private(&bo), Err(Error::Forbidden(_))));
    s.start_private(&ana).unwrap();
    let id = t.match_id.clone();
    assert!(s.state(&id).is_ok(), "started at once");
    assert_eq!(s.private_view(&pr.code).unwrap().state, RoomState::Started);
    let live = s.live_matches().unwrap();
    let m = live.iter().find(|m| m.match_id == id).unwrap();
    assert_eq!(m.seats[0].agent_name.as_deref(), Some("Cascadia"));
    assert_eq!(m.seats[1].agent_name.as_deref(), Some("Gulf League"));
    assert_eq!(m.seats[2].kind, SeatFill::House);
    assert!(m.seats.iter().all(|x| x.regions.is_some()));
    wait_end(&s, &id).await;
    for _ in 0..2_000 {
        s.tick(1_001);
        if !s.recent_matches(20).unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let recent = s.recent_matches(20).unwrap();
    let r = recent.iter().find(|r| r.match_id == id).unwrap();
    assert!(r.winner_colour.is_some() && r.path.is_some() && r.ended_at > 0);
    let held: u32 = r.seats.iter().filter_map(|x| x.regions).sum();
    assert!(held > 0);
    assert!(s.live_matches().unwrap().iter().all(|m| m.match_id != id));
}

/// The owner coaching view: only the seat's player gets a token; it opens
/// that seat's private view and nothing else; directives reach the agent.
#[tokio::test(start_paused = true)]
async fn the_owner_link_opens_its_own_seat_only_and_carries_directives() {
    let s = server(Config::default());
    s.tick(1_000);
    let (ana, bo) = (PlayerId::new("ana"), PlayerId::new("bo"));
    // Before the room starts the link already works.
    let room = s.join(&bo, &req()).unwrap();
    let rt = s.owner_token(&room.match_id, &bo).unwrap().unwrap();
    let v: serde_json::Value =
        serde_json::from_str(&s.owner_view(&room.match_id, &rt).unwrap()).unwrap();
    assert_eq!(v["charter"]["brief"], "Hold the coast.");
    assert_eq!(v["starts_at"], room.starts_at);
    assert!(matches!(
        s.owner_directive(&room.match_id, &rt, "hold"),
        Err(Error::Invalid(_))
    ));

    let pledged = JoinRequest {
        pledges: vec!["keep_every_pact".into()],
        ..req()
    };
    let t = s.play_now(&ana, &pledged).unwrap();
    assert_eq!(
        s.pledges(&t.match_id, &t.seat).unwrap(),
        vec![("keep_every_pact".to_string(), true)]
    );
    let tok = s.owner_token(&t.match_id, &ana).unwrap().unwrap();
    assert!(tok.starts_with('o') && tok.len() == 49);
    assert_eq!(s.owner_token(&t.match_id, &ana).unwrap().unwrap(), tok);
    assert_eq!(s.owner_token(&t.match_id, &bo).unwrap(), None);
    let forbidden = |r: mandate_types::Result<String>| matches!(r, Err(Error::Forbidden(_)));
    // Wrong match, wrong seat, tampered, junk: all the same refusal.
    assert!(forbidden(s.owner_view(&room.match_id, &tok)));
    assert!(forbidden(s.owner_view(&t.match_id, &rt)));
    let mut bad = tok.clone();
    bad.replace_range(48.., if tok.ends_with('0') { "1" } else { "0" });
    assert!(forbidden(s.owner_view(&t.match_id, &bad)));
    assert!(forbidden(s.owner_view(&t.match_id, "")));
    assert!(forbidden(s.owner_view(&MatchId::new("nope"), &tok)));

    let view = |s: &MatchServer| -> serde_json::Value {
        serde_json::from_str(&s.owner_view(&t.match_id, &tok).unwrap()).unwrap()
    };
    let v = view(&s);
    assert_eq!(v["seat"], t.seat.0);
    assert_eq!(v["charter"]["brief"], "Hold the coast.");
    assert_eq!(v["charter"]["risk"], 3);
    assert!(v["policy"]["weights"]["care"].is_number());
    assert!(v["charter"]["victory"]["path"].is_string());
    assert_eq!(v["pledges"][0]["pledge"], "keep_every_pact");
    assert_eq!(v["pledges"][0]["kept"], true);

    // Answer the first moment with a private reason, after an owner order.
    let mut answered = false;
    for _ in 0..200 {
        if let Ok(Some(m)) = s.moment(&t.match_id, &t.seat) {
            s.owner_directive(&t.match_id, &tok, "Defend the capital")
                .unwrap();
            let v = view(&s);
            assert_eq!(v["moment"]["open"], true);
            assert_eq!(v["directive"]["text"], "Defend the capital");
            assert_eq!(v["directive"]["state"], "pending");
            let mv = s.moment(&t.match_id, &t.seat).unwrap().unwrap();
            assert_eq!(
                mv.commander.and_then(|c| c.order).as_deref(),
                Some("Defend the capital")
            );
            s.answer(
                &t.match_id,
                &t.seat,
                &m.moment,
                r#"{"policy":{"weights":{"care":1}},"statement":"Calm.","reason":"Shore up the coast first."}"#,
            )
            .unwrap();
            answered = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(answered);
    for _ in 0..200 {
        if view(&s)["reason"] == "Shore up the coast first." {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let v = view(&s);
    assert_eq!(v["reason"], "Shore up the coast first.");
    assert_eq!(v["directive"]["state"], "read");
    // The public feed never carries the reason.
    let public = serde_json::to_string(&s.events_since(&t.match_id, 0).unwrap()).unwrap();
    assert!(!public.contains("Shore up"));
    assert!(!serde_json::to_string(&s.state(&t.match_id).unwrap())
        .unwrap()
        .contains("Shore up"));
}
