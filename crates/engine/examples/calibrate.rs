//! Play many seeded matches between five archetype policies and report how they end.
//! `cargo run --release -p mandate-engine --example calibrate -- [matches]`

use mandate_engine::{testmap, Map, Match, MomentInput, Path, PolicyInput, Tuning};
use std::collections::BTreeMap;
use std::sync::Arc;

const STYLES: [(&str, &str); 5] = [
    (
        "industrialist",
        r#"{"weights":{"invest":0.5,"found":0.2,"link":0.3},"sector_focus":["making","energy"],"fund_bid":"return"}"#,
    ),
    (
        "steward",
        r#"{"weights":{"fortify":0.4,"care":0.4,"invest":0.2},"fortify_hazards":["storm","flood"]}"#,
    ),
    (
        "connector",
        r#"{"weights":{"invest":0.4,"found":0.3,"care":0.3},"sector_focus":["visitors"]}"#,
    ),
    (
        "opportunist",
        r#"{"weights":{"military":0.6,"invest":0.4},"sector_focus":["making"]}"#,
    ),
    (
        "scholar",
        r#"{"weights":{"invest":0.6,"found":0.3,"care":0.1},"sector_focus":["know"]}"#,
    ),
];

fn main() {
    let n: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    let maps: Vec<Arc<Map>> = (0..4)
        .map(|k| Arc::new(Map::load(&testmap::grid(10 + k, 8, 7 + k as u64)).expect("map")))
        .collect();
    let tuning = Arc::new(Tuning::default());
    let mut paths: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_style: BTreeMap<&str, usize> = BTreeMap::new();
    let mut seasons = 0u64;
    let mut prog: BTreeMap<&str, ([f64; 5], usize)> = BTreeMap::new();
    let start = std::time::Instant::now();
    for seed in 0..n {
        let map = maps[(seed % 4) as usize].clone();
        let mut m = Match::new(map, tuning.clone(), seed, 4).expect("match");
        // Four of the five styles, rotating by seed.
        let seat: Vec<usize> = (0..4).map(|b| (b + seed as usize) % 5).collect();
        for b in 0..4 {
            let p: PolicyInput = serde_json::from_str(STYLES[seat[b]].1).expect("json");
            m.set_policy(b, &p).expect("policy");
        }
        while !m.is_over() {
            if m.state().season == 9 {
                for b in 0..4 {
                    if STYLES[seat[b]].0 == "opportunist" {
                        let t = (b + 1) % 4;
                        let _ = m.apply(b, MomentInput::DeclareWar { target: t as u8 });
                    }
                }
            }
            m.step().expect("step");
        }
        seasons += m.state().season as u64;
        for b in 0..4 {
            let e = prog.entry(STYLES[seat[b]].0).or_insert(([0.0; 5], 0));
            for (k, v) in m.progress(b).iter().enumerate() {
                e.0[k] += v.to_f64();
            }
            e.1 += 1;
        }
        let first = &m.standings()[0];
        let path = m.outcome().map(|o| o.path).unwrap_or(Path::Score);
        *paths.entry(format!("{path:?}")).or_default() += 1;
        *by_style
            .entry(STYLES[seat[first.bloc as usize]].0)
            .or_default() += 1;
    }
    let el = start.elapsed();
    println!(
        "{n} matches, mean length {:.1} seasons, {:.2} ms per match (incl. baseline)\n",
        seasons as f64 / n as f64,
        el.as_secs_f64() * 1000.0 / n as f64
    );
    println!("how matches ended:");
    for (k, v) in &paths {
        println!("  {k:<12} {:>5.1}%", *v as f64 * 100.0 / n as f64);
    }
    println!("\nmean progress at the end: dominion ascendancy renown prosperity concord");
    for (k, (v, c)) in &prog {
        let c = *c as f64;
        println!(
            "  {k:<14} {:>5.2} {:>5.2} {:>5.2} {:>5.2} {:>5.2}",
            v[0] / c,
            v[1] / c,
            v[2] / c,
            v[3] / c,
            v[4] / c
        );
    }
    println!("\nwinner's style (each style plays 80% of matches):");
    for (k, v) in &by_style {
        println!("  {k:<14} {:>5.1}%", *v as f64 * 100.0 / n as f64);
    }
}
