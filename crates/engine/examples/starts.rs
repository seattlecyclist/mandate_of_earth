//! Print how a seed cuts a real map into starting blocs: names, regions and shares.
//! `cargo run -p mandate-engine --example starts -- data/maps/us.json [seed] [blocs]`

use mandate_engine::{Map, Match, Tuning};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).map_or("data/maps/us.json", String::as_str);
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(4);
    let text = std::fs::read_to_string(path).expect("map file");
    let data: mandate_types::MapData = serde_json::from_str(&text).expect("map json");
    let map = Arc::new(Map::load(&data).expect("map"));
    let m = Match::new(map.clone(), Arc::new(Tuning::default()), seed, n).expect("match");
    let s = m.state();
    let total_p: f64 = s.regions.iter().map(|r| r.population.to_f64()).sum();
    for b in 0..n {
        let mine: Vec<&str> = (0..map.len())
            .filter(|&i| s.regions[i].owner as usize == b)
            .map(|i| map.regions[i].name.as_str())
            .collect();
        let p = s.bloc_population(b).to_f64() / total_p * 100.0;
        let y = s.bloc_output(b).to_f64()
            / s.regions.iter().map(|r| r.output.to_f64()).sum::<f64>()
            * 100.0;
        print!("{y:>5.1}% output  ");
        println!(
            "{:<16} {:>4.1}% of people  {}",
            m.bloc_name(b),
            p,
            mine.join(", ")
        );
    }
}
