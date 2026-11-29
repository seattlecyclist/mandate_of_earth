//! Regression evals over a corpus, including the committed synthetic one.

use mandate_engine::Tuning;
use mandate_evals::case::{self, Maps};
use mandate_evals::sim::Mode;
use mandate_evals::{knobs, regress, synth};
use std::sync::Arc;

fn grid() -> (Maps, Vec<case::Case>) {
    let maps = Maps::load("grid:10x8:7").unwrap();
    let t = Arc::new(Tuning::default());
    let cases = synth::corpus(&maps.all(), &t, 1, 10, 4).unwrap();
    (maps, cases)
}

#[test]
fn same_rules_match_and_new_rules_are_reported_as_counterfactuals() {
    let (maps, cases) = grid();
    let r = regress::run(&cases, &maps, Arc::new(Tuning::default()), Mode::Replay).unwrap();
    assert_eq!(
        (r.same_rules, r.divergences, r.winner_changed),
        (10, 0, 0.0)
    );
    assert_eq!(r.recorded_paths, r.candidate.paths);
    let t = Tuning::default();
    let harder = knobs::set(&t, "stage_cost", 0.9).unwrap();
    let r = regress::run(&cases, &maps, Arc::new(harder), Mode::Resim).unwrap();
    assert_eq!((r.same_rules, r.divergences), (0, 0));
    assert!(regress::markdown(&r).contains("counterfactual"));
}

#[test]
fn a_tampered_log_is_a_determinism_failure() {
    let (maps, mut cases) = grid();
    cases[0].engine.hashes[3] ^= 1;
    let r = regress::run(&cases, &maps, Arc::new(Tuning::default()), Mode::Replay).unwrap();
    assert_eq!(r.divergences, 1);
    assert_eq!(r.cases[0].exact, "diverged at season 4");
}

/// The committed corpus replays on this build. Prints the report; fails only
/// on errors or a divergence under the recorded rules.
#[test]
fn committed_corpus_regression_report() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let maps = Maps::load(&format!(
        "{root}/data/maps/us.json,{root}/data/maps/brazil.json"
    ))
    .unwrap();
    let cases = case::read(&format!("{root}/evals/corpus/synthetic.jsonl")).unwrap();
    let r = regress::run(&cases, &maps, Arc::new(Tuning::default()), Mode::Replay).unwrap();
    println!("{}", regress::markdown(&r));
    assert_eq!(
        r.divergences, 0,
        "a replay under the recorded rules diverged"
    );
}
