//! Run one match on the synthetic map and print a season-by-season summary.
//! `cargo run -p mandate-engine --example sim -- [seed] [idle]`

use mandate_engine::{testmap, Map, Match, MomentInput, Policy, Tuning};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(42);
    let idle = args.get(2).is_some_and(|s| s == "idle");
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).expect("map"));
    let mut m = Match::new(map, Arc::new(Tuning::default()), seed, 4).expect("match");
    if idle {
        for b in 0..4 {
            m.apply(
                b,
                MomentInput::Policy {
                    policy: Policy::idle(),
                },
            )
            .expect("idle");
        }
    }
    println!("season  {:>34}  hash", "output per bloc (bn per season)");
    while let Ok(ev) = m.step() {
        let s = m.state();
        let ys: Vec<String> = (0..4)
            .map(|b| format!("{:>8.1}", s.bloc_output(b).to_f64() / 1000.0))
            .collect();
        let shocks = ev
            .iter()
            .filter(|e| matches!(e, mandate_engine::SeasonEvent::Shock { .. }))
            .count();
        println!(
            "{:>6}  {}  {:016x}  actions {:>3} shocks {:>2}",
            s.season,
            ys.join(""),
            s.hash(),
            ev.len() - shocks,
            shocks
        );
    }
}
