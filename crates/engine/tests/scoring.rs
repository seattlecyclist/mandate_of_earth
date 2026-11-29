//! Moments schedule, charters, pledges, standings.

use mandate_engine::moments::{MAX_EXTRA, MAX_MOMENTS};
use mandate_engine::{testmap, Charter, Due, Map, Match, MomentInput, Pledge, Tuning};
use std::sync::Arc;

fn new(seed: u64) -> Match {
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap());
    Match::new(map, Arc::new(Tuning::default()), seed, 4).unwrap()
}

#[test]
fn scheduled_moments_and_a_war_moment() {
    let mut m = new(3);
    assert_eq!(m.moments_due().len(), 4);
    assert!(m.moments_due().iter().all(|(_, d)| *d == Due::Scheduled));
    let mut opened = vec![0usize; 41];
    opened[0] = 4;
    m.apply(0, MomentInput::DeclareWar { target: 1 }).unwrap();
    while m.step().is_ok() {
        opened[m.state().season as usize] = m.moments_due().len();
        if m.state().season == 1 {
            let due: Vec<_> = m.moments_due().to_vec();
            assert!(
                due.contains(&(0, Due::War)) && due.contains(&(1, Due::War)),
                "{due:?}"
            );
        }
    }
    for s in [9, 19, 29] {
        if s < m.state().season as usize {
            assert_eq!(
                opened[s],
                4 - m.state().blocs.iter().filter(|b| !b.alive).count(),
                "season {s}"
            );
        }
    }
    assert!(m
        .state()
        .blocs
        .iter()
        .all(|b| b.moments <= MAX_MOMENTS && b.extra_moments <= MAX_EXTRA));
}

#[test]
fn pledges_are_checked_and_charters_only_set_at_the_start() {
    let mut m = new(4);
    let charter = Charter {
        pledges: vec![
            Pledge::NeverDeclareWar,
            Pledge::KeepEveryPact,
            Pledge::NoRegionBelow { wellbeing: 0 },
        ],
        risk: 9,
    };
    m.set_charter(0, charter.clone()).unwrap();
    assert_eq!(m.state().blocs[0].charter.risk, 5, "risk clamps to 1..=5");
    m.apply(0, MomentInput::DeclareWar { target: 2 }).unwrap();
    m.step().unwrap();
    assert!(m.set_charter(1, charter).is_err());
    let st = m.standings();
    let mine = st.iter().find(|s| s.bloc == 0).unwrap();
    // Two of three pledges kept: the war broke one.
    assert_eq!(mine.pledges.to_f64().round(), 67.0);
}

#[test]
fn standings_rank_everyone_once() {
    let mut m = new(5);
    m.run_to_end();
    let st = m.standings();
    let mut places: Vec<u8> = st.iter().map(|s| s.place).collect();
    places.sort();
    assert_eq!(places, vec![1, 2, 3, 4]);
    if let Some(o) = m.outcome() {
        assert_eq!(st[0].bloc, o.winner);
    }
}

#[test]
fn a_maps_balance_scales_its_victory_bars_and_replays() {
    let plain = testmap::grid(10, 8, 7);
    let mut tuned = plain.clone();
    tuned.balance.dominion = 2.0;
    tuned.balance.renown = 1.5;
    let (a, b) = (
        Arc::new(Map::load(&plain).unwrap()),
        Arc::new(Map::load(&tuned).unwrap()),
    );
    let mut same = plain.clone();
    same.balance = Default::default();
    assert_eq!(
        a.hash,
        Map::load(&same).unwrap().hash,
        "defaults keep the hash"
    );
    assert_ne!(a.hash, b.hash, "a tuned map hashes its balance");
    let t = Arc::new(Tuning::default());
    let (ma, mut mb) = (
        Match::new(a, t.clone(), 5, 4).unwrap(),
        Match::new(b.clone(), t.clone(), 5, 4).unwrap(),
    );
    let (da, db) = (ma.diagnose(0)[0].need, mb.diagnose(0)[0].need);
    assert!(
        (db.to_f64() - 2.0 * da.to_f64()).abs() < 1e-3,
        "{da:?} {db:?}"
    );
    assert_eq!(
        mb.log().tuning_hash,
        t.hash(),
        "the log names the shared tuning"
    );
    while mb.step().is_ok() {}
    mandate_engine::replay(b, t, mb.log()).unwrap();
}
