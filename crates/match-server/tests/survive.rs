//! A match survives its process dying: the process is killed mid match (its
//! runtime dropped, every task gone), a new process resumes the match from the
//! journal, and the match ends with exactly the signed log an uninterrupted
//! run makes.

use std::sync::Arc;
use std::time::Duration;

use mandate_agents::persona::Persona;
use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::actor::{resume, spawn, Pace, Setup};
use mandate_match_server::durable::{Journal, LiveStore, MemoryLive};
use mandate_match_server::house::ScriptedHouse;
use mandate_match_server::live::Handle;
use mandate_match_server::log::Signer;
use mandate_match_server::rooms::{Charter, Occupant, Started};
use mandate_types::{Event, MatchId, MomentKind, PlayerId, SeatId};

fn setup(journal: Option<Journal>) -> Setup {
    let charter = Charter {
        civ: "Cascadia".into(),
        charter: "Grow fast.".into(),
        pledges: vec![],
        risk: 3,
    };
    let mut seats = vec![Occupant::Player(PlayerId::new("acct-1"), Some(charter))];
    seats.extend(Persona::ALL[..3].iter().map(|p| Occupant::House(*p)));
    Setup {
        started: Started {
            id: MatchId::new("us-1800-1"),
            country: "us".into(),
            starts_at: 1_800,
            seed: 77,
            seats,
        },
        map: Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap()),
        tuning: Arc::new(Tuning::default()),
        house: Arc::new(ScriptedHouse),
        signer: Arc::new(Signer::from_seed([4; 32])),
        pace: Pace::LIVE,
        journal,
    }
}

/// The player's agent: answers every moment it sees, the same way each time.
/// It knows nothing about restarts; it just keeps calling.
fn agent(h: Handle) {
    let me = SeatId::new("red");
    tokio::spawn(async move {
        while h.replay().is_err() {
            if let Some(v) = h.moment(&me) {
                let text = match v.moment.kind {
                    MomentKind::Respond => r#"{"answers":[]}"#.to_string(),
                    _ => format!(
                        r#"{{"policy":{{"weights":{{"invest":0.6,"military":0.4}}}},"statement":"Season {} and we hold."}}"#,
                        v.moment.season.0
                    ),
                };
                let _ = h.answer(&me, &v.moment, &text);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

fn paused() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
}

async fn until(h: &Handle, done: impl Fn(&Handle) -> bool) {
    for _ in 0..20_000 {
        if done(h) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("timed out");
}

fn uninterrupted() -> String {
    paused().block_on(async {
        let h = spawn(setup(None)).unwrap();
        agent(h.clone());
        until(&h, |h| h.replay().is_ok()).await;
        h.replay().unwrap()
    })
}

/// Run a match, kill its process when `kill_when` holds, resume it in a new
/// process, and return (signed log, events seen before the kill, events after).
fn killed_and_resumed(kill_when: fn(&Handle) -> bool) -> (String, Vec<Event>, Vec<Event>) {
    let store: Arc<dyn LiveStore> = Arc::new(MemoryLive::default());
    let first = Journal::new(store.clone());
    let before = {
        let rt = paused();
        let before = rt.block_on(async {
            let h = spawn(setup(Some(first.clone()))).unwrap();
            agent(h.clone());
            until(&h, kill_when).await;
            h.events_since(0)
        });
        drop(rt); // The process dies: every task is gone, mid whatever it was doing.
        before
    };
    assert!(first.close(Duration::from_secs(5)));

    let second = Journal::new(store);
    let signer = Signer::from_seed([4; 32]);
    let (mut saved, bad) = second.load(&signer).unwrap();
    assert_eq!((saved.len(), bad), (1, 0), "one match to resume");
    let played = saved[0].log.as_ref().map_or(0, |l| l.hashes.len());
    assert!(
        played >= 10,
        "resumed from season {played}, not from the start"
    );
    let rt = paused();
    let (log, after) = rt.block_on(async {
        let h = resume(setup(Some(second.clone())), saved.remove(0)).unwrap();
        assert_eq!(
            h.seat_of(&PlayerId::new("acct-1")),
            Some(SeatId::new("red")),
            "the player gets their seat back"
        );
        agent(h.clone());
        until(&h, |h| h.replay().is_ok()).await;
        (h.replay().unwrap(), h.events_since(0))
    });
    (log, before, after)
}

fn season(h: &Handle) -> u32 {
    h.state().season.0
}

#[test]
fn a_match_killed_between_seasons_ends_exactly_as_if_it_never_stopped() {
    let clean = uninterrupted();
    let (log, before, after) = killed_and_resumed(|h| season(h) >= 13);
    assert_eq!(log, clean, "byte-identical signed log");
    // Cursors mean the same event after the restart: the old events are a prefix
    // of the new list, apart from events of the season that was cut short.
    let saved = after
        .iter()
        .zip(&before)
        .take_while(|(a, b)| a == b)
        .count();
    assert!(saved > 0 && saved <= before.len());
    assert!(matches!(after.last(), Some(Event::MatchEnded(_))));
}

#[test]
fn a_match_killed_inside_an_open_moment_reopens_it_and_ends_the_same() {
    let clean = uninterrupted();
    let (log, ..) =
        killed_and_resumed(|h| season(h) >= 10 && h.moment(&SeatId::new("red")).is_some());
    assert_eq!(log, clean, "byte-identical signed log");
}

mod server {
    use std::collections::BTreeMap;

    use mandate_match_server::server::{Config, MatchServer};
    use mandate_match_server::store::{LogStore, MemoryStore};
    use mandate_types::services::MatchService;
    use mandate_types::JoinRequest;

    use super::*;

    fn server(journal: Journal, logs: Arc<MemoryStore>) -> MatchServer {
        let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
        MatchServer::new(
            Config::default(),
            BTreeMap::from([("us".to_string(), map)]),
            Arc::new(Tuning::default()),
            Arc::new(ScriptedHouse),
            Arc::new(Signer::from_seed([2; 32])),
        )
        .with_store(logs)
        .with_journal(journal)
    }

    #[test]
    fn a_new_server_picks_up_the_running_match_and_cleans_up_after_it() {
        let live: Arc<dyn LiveStore> = Arc::new(MemoryLive::default());
        let logs = Arc::new(MemoryStore::default());
        let ana = PlayerId::new("ana");
        let req = JoinRequest {
            country: "us".into(),
            civ: "Gulf League".into(),
            charter: "Hold the coast.".into(),
            pledges: vec![],
            risk: 3,
            seat: None,
        };
        let first = Journal::new(live.clone());
        let (id, cursor) = {
            let rt = paused();
            let out = rt.block_on(async {
                let s = server(first.clone(), logs.clone());
                let t = s.play_now(&ana, &req).unwrap();
                let h = &t.match_id;
                for _ in 0..4_000 {
                    if s.state(h).unwrap().season.0 >= 6 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                let cursor = s.events_since(h, 0).unwrap().len() as u64;
                (t.match_id, cursor)
            });
            drop(rt);
            out
        };
        assert!(first.close(Duration::from_secs(5)));
        assert_eq!(live.all().unwrap().len(), 1, "the running match is saved");

        let rt = paused();
        rt.block_on(async {
            let s = server(Journal::new(live.clone()), logs.clone());
            let (resumed, bad) = s.resume().unwrap();
            assert_eq!((resumed, bad), (vec![id.clone()], 0));
            assert_eq!(s.seat_of(&id, &ana).unwrap(), Some(SeatId::new("red")));
            assert!(s.state(&id).unwrap().season.0 >= 5);
            // A watcher's cursor from before the restart carries on.
            let since = s.events_since(&id, cursor.saturating_sub(1)).unwrap();
            assert!(!since.is_empty());
            for _ in 0..4_000 {
                s.tick(mandate_match_server::server::now());
                if s.replay(&id).is_ok() && live.all().unwrap().is_empty() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            panic!("the match never ended, or its snapshot was never removed");
        });
        assert!(
            logs.load(&id).unwrap().is_some(),
            "the signed log is stored"
        );
    }
}
