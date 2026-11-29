//! Re-running archived matches: exact replay, counterfactual re-sim and re-play.

use mandate_engine::{testmap, Map, Tuning};
use mandate_evals::sim::{self, Mode};
use mandate_evals::{knobs, synth};
use std::sync::Arc;

fn corpus() -> (Arc<Map>, Arc<Tuning>, Vec<mandate_evals::case::Case>) {
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap());
    let t = Arc::new(Tuning::default());
    let cases = synth::corpus(std::slice::from_ref(&map), &t, 1, 12, 4).unwrap();
    (map, t, cases)
}

#[test]
fn same_rules_replay_exactly_and_every_mode_agrees() {
    let (map, t, cases) = corpus();
    for c in &cases {
        let exact = sim::run(c, map.clone(), t.clone(), Mode::Exact).unwrap();
        assert_eq!(exact.diverged_at, None, "{}", c.match_id);
        assert_eq!((exact.outcome, &exact.standings), (c.outcome, &c.standings));
        assert_eq!(exact.seasons.len(), c.engine.hashes.len());
        assert!(exact.start_pieces >= 1.0);
        // Scripted seats deciding afresh, in server order, reproduce the log.
        let again = sim::run(c, map.clone(), t.clone(), Mode::Replay).unwrap();
        assert_eq!(
            (again.outcome, &again.standings),
            (c.outcome, &c.standings),
            "{}",
            c.match_id
        );
    }
}

#[test]
fn new_rules_are_caught_by_exact_and_re_simulated_counterfactually() {
    let (map, t, cases) = corpus();
    let harder = Arc::new(
        knobs::set(
            &t,
            "stage_cost",
            knobs::get(&t, "stage_cost").unwrap() * 2.0,
        )
        .unwrap(),
    );
    let mut moved = 0;
    for c in &cases {
        let exact = sim::run(c, map.clone(), harder.clone(), Mode::Exact).unwrap();
        assert!(exact.diverged_at.is_some(), "{}", c.match_id);
        let re = sim::run(c, map.clone(), harder.clone(), Mode::Resim).unwrap();
        moved += usize::from(re.outcome != c.outcome || re.standings != c.standings);
    }
    assert!(moved > 0, "doubling the Frontier cost changes some match");
}

#[test]
fn knobs_round_trip_plain_decimals() {
    let t = Tuning::default();
    assert!((knobs::get(&t, "stage_cost").unwrap() - 0.38).abs() < 1e-6);
    let u = knobs::load(None, Some("stage_cost=0.43,seasons=36")).unwrap();
    assert!((knobs::get(&u, "stage_cost").unwrap() - 0.43).abs() < 1e-6);
    assert_eq!(u.seasons, 36);
    assert!(knobs::load(None, Some("nope=1")).is_err());
}
