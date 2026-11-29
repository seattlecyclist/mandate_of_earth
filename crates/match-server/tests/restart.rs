//! A panicking match actor is rebuilt from its last season, and gives up cleanly.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use mandate_agents::persona::Persona;
use mandate_engine::{testmap, Map, Tuning};
use mandate_match_server::actor::{spawn, Pace, Setup};
use mandate_match_server::house::House;
use mandate_match_server::log::{verify_replay, Signer};
use mandate_match_server::rooms::{Occupant, Started};
use mandate_types::services::HouseModel;
use mandate_types::{Event, MatchId, SeatId};

/// Panics on the listed calls to `model`, plays scripted otherwise.
struct Flaky(AtomicU32, Vec<u32>);
impl House for Flaky {
    fn model(&self, _: &MatchId, _: &SeatId, _: Persona) -> Option<Box<dyn HouseModel + Send>> {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        if self.1.contains(&n) || self.1.contains(&u32::MAX) {
            panic!("injected crash at call {n}");
        }
        None
    }
    fn fund_left(&self) -> u64 {
        0
    }
}

fn map() -> Arc<Map> {
    Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap())
}

fn setup(crash: Vec<u32>) -> Setup {
    Setup {
        started: Started {
            id: MatchId::new("us-1"),
            country: "us".into(),
            starts_at: 0,
            seed: 5,
            seats: Persona::ALL[..4]
                .iter()
                .map(|p| Occupant::House(*p))
                .collect(),
        },
        map: map(),
        tuning: Arc::new(Tuning::default()),
        house: Arc::new(Flaky(AtomicU32::new(0), crash)),
        signer: Arc::new(Signer::from_seed([3; 32])),
        pace: Pace::LIVE,
        journal: None,
    }
}

async fn end(h: &mandate_match_server::live::Handle) {
    for _ in 0..3_000 {
        if h.events_since(0)
            .iter()
            .any(|e| matches!(e, Event::MatchEnded(_)))
        {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("never ended");
}

#[tokio::test(start_paused = true)]
async fn a_crash_mid_match_resumes_from_the_last_season() {
    let clean = spawn(setup(vec![])).unwrap();
    end(&clean).await;
    // Calls 0-3 are the first moment; call 6 falls in the second.
    let crashy = spawn(setup(vec![6])).unwrap();
    end(&crashy).await;
    let key = Signer::from_seed([3; 32]).verifying_key();
    let a = verify_replay(
        &serde_json::from_str(&clean.replay().unwrap()).unwrap(),
        &key,
        map(),
        Arc::new(Tuning::default()),
    )
    .unwrap();
    let b = verify_replay(
        &serde_json::from_str(&crashy.replay().unwrap()).unwrap(),
        &key,
        map(),
        Arc::new(Tuning::default()),
    )
    .unwrap();
    assert_eq!(
        a.1.hash(),
        b.1.hash(),
        "the rebuilt match plays out identically"
    );
    assert_eq!(a.0.moments.len(), b.0.moments.len());
}

#[tokio::test(start_paused = true)]
async fn an_actor_that_keeps_crashing_ends_the_match() {
    let h = spawn(setup(vec![u32::MAX])).unwrap();
    end(&h).await;
    assert!(
        h.replay().is_ok(),
        "a signed log of what was played is still kept"
    );
}
