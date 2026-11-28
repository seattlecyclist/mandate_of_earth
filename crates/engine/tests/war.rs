//! War: declarations, assaults, conquest, capitals, replay.

use mandate_engine::{replay, testmap, Map, Match, MomentInput, PolicyInput, SeasonEvent, Tuning};
use std::sync::Arc;

fn setup(seed: u64) -> (Arc<Map>, Match) {
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap());
    let m = Match::new(map.clone(), Arc::new(Tuning::default()), seed, 4).unwrap();
    (map, m)
}

fn neighbour_of(m: &Match, b: usize) -> usize {
    let s = m.state();
    let map = m.map();
    (0..s.regions.len())
        .filter(|&i| s.regions[i].owner as usize == b)
        .flat_map(|i| {
            map.adj[i]
                .iter()
                .map(|&j| s.regions[j as usize].owner as usize)
        })
        .find(|&o| o != b)
        .unwrap()
}

fn warmonger() -> PolicyInput {
    serde_json::from_str(r#"{"weights":{"military":0.8,"invest":0.2},"sector_focus":["making"]}"#)
        .unwrap()
}

#[test]
fn an_aggressor_takes_regions_and_the_log_replays() {
    let (map, mut m) = setup(42);
    let victim = neighbour_of(&m, 0);
    m.set_policy(0, &warmonger()).unwrap();
    m.apply(
        0,
        MomentInput::DeclareWar {
            target: victim as u8,
        },
    )
    .unwrap();
    assert!(m.state().at_war(0, victim) && m.state().at_war(victim, 0));
    let start: usize = m.state().regions.iter().filter(|r| r.owner == 0).count();
    let mut won = 0;
    let mut fought = 0;
    while let Ok(ev) = m.step() {
        for e in &ev {
            if let SeasonEvent::Assault {
                bloc: 0, won: w, ..
            } = e
            {
                fought += 1;
                won += *w as usize;
            }
        }
    }
    let end: usize = m.state().regions.iter().filter(|r| r.owner == 0).count();
    assert!(fought > 0 && won > 0, "fought {fought} won {won}");
    assert!(end > start, "{start} -> {end}");
    let again = replay(map, Arc::new(Tuning::default()), m.log()).unwrap();
    assert_eq!(again.hash(), m.state().hash());
}

#[test]
fn peace_means_no_assaults_and_war_costs_output() {
    let (_, mut peace) = setup(9);
    let (_, mut war) = setup(9);
    let victim = neighbour_of(&war, 0);
    peace.set_policy(0, &warmonger()).unwrap();
    war.set_policy(0, &warmonger()).unwrap();
    war.apply(
        0,
        MomentInput::DeclareWar {
            target: victim as u8,
        },
    )
    .unwrap();
    let mut assaults = 0;
    while let Ok(ev) = peace.step() {
        assaults += ev
            .iter()
            .filter(|e| matches!(e, SeasonEvent::Assault { .. }))
            .count();
    }
    war.run_to_end();
    assert_eq!(assaults, 0);
    // The victim of a war ends poorer than the same bloc left in peace.
    assert!(war.state().bloc_output(victim) < peace.state().bloc_output(victim));
}

#[test]
fn cannot_declare_war_on_yourself() {
    let (_, mut m) = setup(1);
    m.apply(2, MomentInput::DeclareWar { target: 2 }).unwrap();
    m.apply(2, MomentInput::DeclareWar { target: 77 }).unwrap();
    assert_eq!(m.state().blocs[2].at_war, 0);
}
