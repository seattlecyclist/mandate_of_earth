//! Fun metrics: per match, in aggregate, and the flags they raise.

use mandate_engine::{testmap, Map, Tuning};
use mandate_evals::fun::{self, MatchFun};
use mandate_evals::sim::Mode;
use mandate_evals::synth;
use std::sync::Arc;

#[test]
fn profiles_are_in_range_and_the_summary_flags_imbalance() {
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap());
    let t = Arc::new(Tuning::default());
    let cases = synth::corpus(std::slice::from_ref(&map), &t, 1, 12, 4).unwrap();
    let profiles: Vec<MatchFun> = cases
        .iter()
        .map(|c| {
            fun::measure(c, map.clone(), t.clone(), Mode::Resim)
                .unwrap()
                .1
        })
        .collect();
    for (c, f) in cases.iter().zip(&profiles) {
        assert_eq!(Some(f.winner.0), c.winner(), "{}", c.match_id);
        assert!((0.0..=1.0).contains(&f.closeness) && (0.0..=1.0).contains(&f.decisive));
        assert!(f.start_pieces >= 1.0 && f.seasons as usize == c.engine.hashes.len());
    }
    let s = fun::summarize(&cases, &profiles);
    assert_eq!(s.matches, 12);
    assert!((s.paths.values().sum::<f64>() - 1.0).abs() < 1e-9);
    assert!((0.0..=1.0).contains(&s.fun) && s.penalty >= 0.0);
    assert!((0.0..=1.0).contains(&s.mean["path_variety"]));
    // Every match ending one way is flagged and penalised.
    let mut same = profiles.clone();
    same.iter_mut().for_each(|f| f.path = "Dominion".into());
    let one = fun::summarize(&cases, &same);
    assert!(one.penalty > s.penalty && one.mean["path_variety"] == 0.0);
    assert!(one
        .flags
        .iter()
        .any(|f| f.starts_with("Dominion ends 100%")));
}

#[test]
fn a_match_without_war_is_flagged() {
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap());
    let t = Arc::new(Tuning::default());
    let c = synth::case(&map, &t, 3, 4).unwrap();
    let mut f = fun::measure(&c, map, t, Mode::Resim).unwrap().1;
    f.wars = 0;
    let s = fun::summarize(std::slice::from_ref(&c), &[f]);
    assert!(
        s.flags.iter().any(|x| x.contains("have a war")),
        "{:?}",
        s.flags
    );
}
