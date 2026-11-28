//! Time match setup and seasons separately. `cargo run --release -p mandate-engine --example bench`

use mandate_engine::{replay, testmap, Map, Match, PolicyInput, Tuning};
use std::sync::Arc;
use std::time::Instant;

fn main() {
    let map = Arc::new(Map::load(&testmap::grid(12, 10, 7)).expect("map"));
    let t = Arc::new(Tuning::default());
    let p: PolicyInput =
        serde_json::from_str(r#"{"weights":{"invest":0.4,"link":0.2,"fortify":0.2,"care":0.2}}"#)
            .expect("json");
    let n: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let start = Instant::now();
    let mut logs = Vec::new();
    for seed in 0..n {
        let mut m = Match::new(map.clone(), t.clone(), seed, 4).expect("match");
        for b in 0..4 {
            m.set_policy(b, &p).expect("policy");
        }
        m.run_to_end();
        logs.push(m.log().clone());
    }
    let play = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let start = Instant::now();
    for seed in 0..n {
        Match::new(map.clone(), t.clone(), seed, 4).expect("match");
    }
    let setup = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let start = Instant::now();
    for log in &logs {
        replay(map.clone(), t.clone(), log).expect("replay");
    }
    let verify = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
    println!("{} regions, 4 blocs, 40 seasons, {n} matches", map.len());
    println!("  setup (bloc cut + do-nothing baseline): {setup:.3} ms");
    println!("  full match:                             {play:.3} ms");
    println!("  verify a log by replay:                 {verify:.3} ms");
}
