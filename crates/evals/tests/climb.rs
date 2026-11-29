//! The rules hill-climb: deterministic, bounded, and proposes rather than edits.

use mandate_engine::{testmap, Map, Tuning};
use mandate_evals::climb::{self, Opts};
use std::sync::Arc;

fn opts() -> Opts {
    Opts {
        maps: vec![Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap())],
        corpus: None,
        matches: 8,
        blocs: 4,
        seed0: 1,
        knobs: vec!["stage_cost".into(), "prosperity_seasons".into()],
        rounds: 2,
        step: 0.2,
    }
}

#[test]
fn climb_is_deterministic_and_reports_ranked_single_changes() {
    let o = opts();
    let t = Arc::new(Tuning::default());
    let r = climb::climb(&o, &t).unwrap();
    // Base, two knobs times two directions times two rounds, two validations.
    assert_eq!(r.evaluations, 1 + 2 * 2 * 2 + 2);
    assert!(r.singles.len() <= 2 && r.singles.iter().all(|s| s.changes.len() == 1));
    assert!(r
        .singles
        .windows(2)
        .all(|w| w[0].objective >= w[1].objective));
    assert!(r.best.objective >= r.base.objective);
    assert!(r.base.changes.is_empty());
    let again = climb::climb(&o, &t).unwrap();
    assert_eq!(again.best.objective, r.best.objective);
    assert_eq!(
        *t,
        Tuning::default(),
        "the search never edits the rules it starts from"
    );
    assert!(climb::markdown(&r).contains("current rules"));
}

#[test]
fn whole_number_constants_step_by_one() {
    let mut o = opts();
    o.knobs = vec!["prosperity_seasons".into()];
    o.rounds = 1;
    let r = climb::climb(&o, &Arc::new(Tuning::default())).unwrap();
    for s in &r.singles {
        let (_, a, b) = &s.changes[0];
        assert_eq!((a - b).abs(), 1.0);
    }
}
