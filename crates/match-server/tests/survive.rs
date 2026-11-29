//! A match survives its process dying: the process is killed mid match (its
//! runtime dropped, every task gone), a new process resumes the match from the
//! journal, and the match ends with exactly the signed log an uninterrupted
//! run makes.

use std::sync::Arc;
use std::time::Duration;

use mandate_agents::persona::Persona;
use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::actor::{resume, spawn, Pace, Setup, RESUME_GRACE};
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

/// Saved match rows (the lobby has its own row).
fn matches_saved(live: &dyn LiveStore) -> usize {
    live.all()
        .unwrap()
        .iter()
        .filter(|(id, _)| !id.0.starts_with('~'))
        .count()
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
                assert_eq!(s.resume().await.unwrap(), (vec![], 0), "nothing saved yet");
                let t = s.play_now(&ana, &req).unwrap();
                let h = &t.match_id;
                for _ in 0..4_000 {
                    if s.state(h).unwrap().season.0 >= 6 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                let cursor = s.events_since(h, 0).unwrap().len() as u64;
                // A deploy: the old server hands its matches over and stops writing.
                assert_eq!(s.drain(Duration::from_secs(20)).await, (1, true));
                assert!(
                    matches!(s.state(h), Err(mandate_types::Error::Limit(_))),
                    "callers are told to try again, not that the match is gone"
                );
                (t.match_id, cursor)
            });
            drop(rt);
            out
        };
        assert_eq!(matches_saved(&*live), 1, "the running match is saved");

        let rt = paused();
        rt.block_on(async {
            let s = server(Journal::new(live.clone()), logs.clone());
            let (resumed, bad) = s.resume().await.unwrap();
            assert_eq!((resumed, bad), (vec![id.clone()], 0));
            assert_eq!(s.seat_of(&id, &ana).unwrap(), Some(SeatId::new("red")));
            assert!(s.state(&id).unwrap().season.0 >= 5);
            // A watcher's cursor from before the restart carries on.
            let since = s.events_since(&id, cursor.saturating_sub(1)).unwrap();
            assert!(!since.is_empty());
            for _ in 0..4_000 {
                s.tick(mandate_match_server::server::now());
                if s.replay(&id).is_ok() && matches_saved(&*live) == 0 {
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

mod handover {
    use std::sync::atomic::{AtomicU32, Ordering};

    use mandate_match_server::house::House;
    use mandate_types::services::HouseModel;
    use mandate_types::{Draft, DraftOption};

    use super::*;

    /// Scripted house seats that count every model call they are asked for.
    #[derive(Default)]
    struct Counting(AtomicU32);
    impl House for Counting {
        fn model(&self, _: &MatchId, _: &SeatId, _: Persona) -> Option<Box<dyn HouseModel + Send>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            None
        }
        fn fund_left(&self) -> u64 {
            0
        }
    }

    fn with(house: Arc<Counting>, journal: Option<Journal>) -> Setup {
        Setup {
            house,
            ..setup(journal)
        }
    }

    /// The player watches; the agent sends a two-option Red Phone draft (or
    /// answers offers) once per moment, from `from` on. Nobody picks, so the
    /// window stays open for the pick time and then plays option 0. `skip`:
    /// a season whose propose moment it leaves alone.
    fn once(h: Handle, skip: Option<u32>) {
        let me = SeatId::new("red");
        tokio::spawn(async move {
            let mut seen = std::collections::BTreeSet::new();
            while h.replay().is_err() {
                h.watching(&me);
                if let Some(v) = h.moment(&me) {
                    let key = (v.moment.season.0, v.moment.kind == MomentKind::Respond);
                    if skip != Some(key.0) || key.1 {
                        if !seen.insert(key) {
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            continue;
                        }
                        let _ = match v.moment.kind {
                            MomentKind::Respond => h.answer(&me, &v.moment, r#"{"answers":[]}"#),
                            _ => {
                                let opt = |w: &str, label: &str| DraftOption {
                                    answer: format!(
                                        r#"{{"policy":{{"weights":{{{w}}}}},"statement":"Season {} is ours."}}"#,
                                        v.moment.season.0
                                    ),
                                    label: label.into(),
                                    pitch: "Because.".into(),
                                };
                                let d = Draft {
                                    options: vec![
                                        opt(r#""military":0.8,"invest":0.2"#, "March"),
                                        opt(r#""invest":1.0"#, "Build"),
                                    ],
                                    brief: "Two ways.".into(),
                                    confidence: 60,
                                };
                                h.draft(&me, &v.moment, &d)
                            }
                        };
                    }
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    #[test]
    fn a_handover_mid_moment_keeps_the_answer_the_time_left_and_every_house_call() {
        let red = SeatId::new("red");
        let calls = Arc::new(Counting::default());
        let clean = paused().block_on(async {
            let h = spawn(with(calls.clone(), None)).unwrap();
            once(h.clone(), None);
            until(&h, |h| h.replay().is_ok()).await;
            h.replay().unwrap()
        });
        let clean_calls = calls.0.load(Ordering::SeqCst);

        let store: Arc<dyn LiveStore> = Arc::new(MemoryLive::default());
        let calls = Arc::new(Counting::default());
        let first = Journal::new(store.clone());
        let rt = paused();
        let (season, left) = rt.block_on(async {
            let h = spawn(with(calls.clone(), Some(first.clone()))).unwrap();
            once(h.clone(), None);
            // Wait for a moment the agent has answered, a few seconds in.
            until(&h, |h| {
                h.state().season.0 >= 10
                    && h.lock()
                        .open
                        .get(&SeatId::new("red"))
                        .is_some_and(|o| o.answer.is_some())
            })
            .await;
            tokio::time::sleep(Duration::from_secs(3)).await;
            let v = h.moment(&red).expect("still open");
            first.start_drain();
            until(&h, |h| h.lock().moved).await;
            assert!(h.moment(&red).is_none(), "the old process holds no window");
            (v.moment.season.0, v.deadline_ms - v.now_ms)
        });
        drop(rt);
        assert!(first.close(Duration::from_secs(5)));

        let second = Journal::new(store);
        let (mut saved, _) = second.load(&Signer::from_seed([4; 32])).unwrap();
        let saved = saved.remove(0);
        let round = saved.round.clone().expect("the open round is saved");
        let frozen = &round.open[&0];
        assert!(
            frozen.answer.is_some() && frozen.draft.is_some(),
            "the agent's draft is saved"
        );
        assert!(frozen.left_ms + 1_000 >= left, "time left is kept");

        let rt = paused();
        let log = rt.block_on(async {
            let h = resume(with(calls.clone(), Some(second.clone())), saved).unwrap();
            let v = h.moment(&red).expect("the window is open again at once");
            assert_eq!(v.moment.season.0, season);
            let now_left = v.deadline_ms - v.now_ms;
            assert!(
                now_left + 1_000 >= left + RESUME_GRACE.as_millis() as u64,
                "nobody is timed out by the restart: {now_left} ms left, had {left}"
            );
            // The agent reconnects but does not answer this moment again: the
            // saved answer must carry it.
            once(h.clone(), Some(season));
            until(&h, |h| h.replay().is_ok()).await;
            h.replay().unwrap()
        });
        assert_eq!(log, clean, "byte-identical signed log");
        assert_eq!(
            calls.0.load(Ordering::SeqCst),
            clean_calls,
            "no house call is made twice"
        );
    }
}

mod lobby {
    use super::server_parts::*;
    use super::*;
    use mandate_types::services::MatchService;

    #[test]
    fn seats_in_a_room_waiting_to_start_survive_a_handover() {
        let live: Arc<dyn LiveStore> = Arc::new(MemoryLive::default());
        let ana = PlayerId::new("ana");
        let first = Journal::new(live.clone());
        // The wall clock: a restored room is judged stale by it.
        let t0 = mandate_match_server::server::now();
        let room = paused().block_on(async {
            let s = server(first.clone());
            s.resume().await.unwrap();
            s.tick(t0);
            let t = s.join(&ana, &req()).unwrap();
            assert_eq!(s.drain(Duration::from_secs(5)).await, (0, true));
            t.match_id
        });

        paused().block_on(async {
            let s = server(Journal::new(live.clone()));
            s.resume().await.unwrap();
            assert_eq!(s.seat_of(&room, &ana).unwrap(), Some(SeatId::new("red")));
            assert!(s.rooms().unwrap().iter().any(|r| r.match_id == room));
            // Its countdown carries on and the match starts with ana in it.
            for t in t0..t0 + 200 {
                if s.tick(t).contains(&room) {
                    assert_eq!(s.seat_of(&room, &ana).unwrap(), Some(SeatId::new("red")));
                    return;
                }
            }
            panic!("the room never started");
        });
    }
}

mod instant {
    use super::server_parts::*;
    use super::*;
    use mandate_types::services::MatchService;

    #[test]
    fn a_play_now_match_is_still_the_players_after_a_handover() {
        let live: Arc<dyn LiveStore> = Arc::new(MemoryLive::default());
        let ana = PlayerId::new("ana");
        let first = Journal::new(live.clone());
        let id = paused().block_on(async {
            let s = server(first.clone());
            s.resume().await.unwrap();
            let t = s.play_now(&ana, &req()).unwrap();
            tokio::time::sleep(Duration::from_secs(10)).await;
            assert_eq!(s.drain(Duration::from_secs(20)).await, (1, true));
            t.match_id
        });
        paused().block_on(async {
            let s = server(Journal::new(live.clone()));
            assert_eq!(s.resume().await.unwrap(), (vec![id.clone()], 0));
            let again = s.play_now(&ana, &req()).unwrap();
            assert_eq!(
                again.match_id, id,
                "asking again rejoins it, no second match"
            );
        });
    }
}

mod server_parts {
    use std::collections::BTreeMap;

    use mandate_match_server::server::{Config, MatchServer};
    use mandate_types::JoinRequest;

    use super::*;

    pub fn server(journal: Journal) -> MatchServer {
        let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
        MatchServer::new(
            Config::default(),
            BTreeMap::from([("us".to_string(), map)]),
            Arc::new(Tuning::default()),
            Arc::new(ScriptedHouse),
            Arc::new(Signer::from_seed([2; 32])),
        )
        .with_journal(journal)
    }

    pub fn req() -> JoinRequest {
        JoinRequest {
            country: "us".into(),
            civ: "Gulf League".into(),
            charter: "Hold the coast.".into(),
            pledges: vec![],
            risk: 3,
            seat: None,
        }
    }
}

/// Startup as production runs it: a blocking store (the Postgres client
/// starts its own runtime on every call, so it panics on an async worker)
/// read from a multi-thread runtime. Without this, resume panicked at boot
/// and the server never ticked a room.
mod on_a_real_runtime {
    use super::server_parts::*;
    use super::*;
    use mandate_match_server::durable::PgLive;
    use mandate_types::services::MatchService;

    /// Behaves like the blocking Postgres client: every call blocks on a
    /// fresh runtime, which panics if the caller is a runtime worker.
    #[derive(Default)]
    struct BlockingLive(MemoryLive);

    fn block<T>(f: impl FnOnce() -> T) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async { f() })
    }

    impl LiveStore for BlockingLive {
        fn put(&self, id: &MatchId, sealed: &str) -> mandate_types::Result<()> {
            block(|| self.0.put(id, sealed))
        }
        fn remove(&self, id: &MatchId) -> mandate_types::Result<()> {
            block(|| self.0.remove(id))
        }
        fn all(&self) -> mandate_types::Result<Vec<(MatchId, String)>> {
            block(|| self.0.all())
        }
    }

    fn multi() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    /// Start, play, hand over and resume with `live`, all on multi-thread runtimes.
    fn hand_over_and_resume(live: Arc<dyn LiveStore>) {
        let ana = PlayerId::new("ana");
        let id = multi().block_on(async {
            let s = server(Journal::new(live.clone()));
            s.resume().await.unwrap();
            let t = s.play_now(&ana, &req()).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(s.drain(Duration::from_secs(20)).await, (1, true));
            t.match_id
        });
        multi().block_on(async {
            let s = server(Journal::new(live.clone()));
            let (resumed, _) = s.resume().await.unwrap();
            assert!(resumed.contains(&id), "the match came over");
            assert!(s.seat_of(&id, &ana).unwrap().is_some());
            s.tick(mandate_match_server::server::now());
            assert!(s.drain(Duration::from_secs(20)).await.1);
        });
    }

    #[test]
    fn a_blocking_store_is_never_read_on_an_async_worker() {
        hand_over_and_resume(Arc::new(BlockingLive::default()));
    }

    #[test]
    fn postgres_resume_and_drain_run_on_the_real_runtime() {
        let Ok(url) = std::env::var("MOE_MATCH_TEST_DATABASE_URL") else {
            eprintln!("MOE_MATCH_TEST_DATABASE_URL unset: skipped");
            return;
        };
        // As production builds it: the live store shares the log store's connection.
        let logs = mandate_match_server::store::PgStore::connect(&url).unwrap();
        let live = Arc::new(PgLive::sharing(&logs).unwrap());
        for (id, _) in live.all().unwrap() {
            live.remove(&id).unwrap();
        }
        hand_over_and_resume(live);
    }
}
