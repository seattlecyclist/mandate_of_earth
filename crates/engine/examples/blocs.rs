//! Print how a seed cuts the synthetic map into four balanced blocs.
//! `cargo run -p mandate-engine --example blocs -- [seed]`

use mandate_engine::{blocs, testmap, Fx, Map};

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(42);
    let (w, h) = (10u32, 8u32);
    let map = Map::load(&testmap::grid(w, h, 7)).expect("map");
    let owner = blocs::partition(&map, seed, 4);
    println!(
        "map {} ({} regions), seed {seed}, map hash {:016x}\n",
        map.id,
        map.len(),
        map.hash
    );
    for y in 0..h {
        let row: String = (0..w)
            .map(|x| format!(" {}", (b'A' + owner[(y * w + x) as usize]) as char))
            .collect();
        println!("  {row}");
    }
    let mut pop = [Fx::ZERO; 4];
    for (i, &o) in owner.iter().enumerate() {
        pop[o as usize] += map.regions[i].population;
    }
    let mean = pop.iter().copied().sum::<Fx>() / Fx::int(4);
    println!();
    for (b, p) in pop.iter().enumerate() {
        let dev = (*p - mean) / mean * Fx::int(100);
        println!(
            "  bloc {}  population {:>6.2} m  ({:+.1}% vs mean)",
            (b'A' + b as u8) as char,
            p.to_f64() / 1e6,
            dev.to_f64()
        );
    }
}
