//! A synthetic country for tests, benchmarks and demos until real maps land.
//! Pure function of its arguments.

use crate::rng::mix;
use mandate_types::{HubKind, LinkData, MapData, RegionData, TerritoryId, HAZARDS, SECTORS};

fn unit(seed: u64, i: u64, k: u64) -> f64 {
    (mix(seed ^ mix(i << 8 | k)) >> 11) as f64 / (1u64 << 53) as f64
}

/// A `w × h` grid country. Coast on the west (ports), mountains in the east,
/// a few big cities, bases and campuses scattered by `seed`.
pub fn grid(w: u32, h: u32, seed: u64) -> MapData {
    let id = |x: u32, y: u32| TerritoryId::new(format!("t-{x}-{y}"));
    let mut regions = Vec::new();
    let mut links = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as u64;
            let u = |k| unit(seed, i, k);
            let city = u(0) < 0.12;
            let pop = if city {
                2e6 + 6e6 * u(1)
            } else {
                1e5 + 9e5 * u(1)
            };
            let per_head = 0.04 + 0.04 * u(2) + if city { 0.03 } else { 0.0 };
            let mut sectors = [0.0; SECTORS];
            for (s, v) in sectors.iter_mut().enumerate() {
                *v = 0.05 + u(10 + s as u64);
            }
            let mut lq = [1.0; SECTORS];
            for (s, v) in lq.iter_mut().enumerate() {
                *v = 0.4 + 2.0 * u(20 + s as u64);
            }
            let mut haz = [0.0; HAZARDS];
            for (k, v) in haz.iter_mut().enumerate() {
                *v = 0.15 * u(30 + k as u64);
            }
            if x == 0 {
                haz[0] += 0.3; // storms on the coast
            }
            let mut hubs = Vec::new();
            if x == 0 {
                hubs.push(HubKind::Port);
            }
            if city || u(40) < 0.15 {
                hubs.push(HubKind::Campus);
            }
            if u(41) < 0.2 {
                hubs.push(HubKind::Plant);
            }
            if x + 1 == w || u(42) < 0.1 {
                hubs.push(HubKind::Park);
            }
            let mut neighbors = Vec::new();
            if x + 1 < w {
                neighbors.push(id(x + 1, y));
            }
            if y + 1 < h {
                neighbors.push(id(x, y + 1));
            }
            for nb in &neighbors {
                links.push(LinkData {
                    a: id(x, y),
                    b: nb.clone(),
                    distance_km: 80.0 + 220.0 * u(50),
                    freight: 0.0,
                });
            }
            regions.push(RegionData {
                id: id(x, y),
                name: format!("Region {x}-{y}"),
                population: pop,
                output: pop * per_head,
                largest_city: pop * if city { 0.6 } else { 0.25 },
                sectors,
                lq,
                infrastructure: 1.0 + 3.0 * u(3) + if city { 1.0 } else { 0.0 },
                wellbeing: 35.0 + 40.0 * u(4),
                hazard_annual: haz,
                terrain: 1.0 + 0.8 * (x as f64 / w.max(2) as f64 - 0.5).max(0.0) * 2.0,
                military_base: u(5) < 0.1,
                port: x == 0,
                culture_sites: (u(6) * 3.0) as u32,
                universities: if city { 3 } else { (u(7) * 1.5) as u32 },
                hub_sites: hubs,
                neighbors,
                fallbacks: vec![],
            });
        }
    }
    MapData {
        id: format!("grid-{w}x{h}-{seed}"),
        name: "Testland".into(),
        trend_growth_annual: 0.02,
        regions,
        links,
        cuts: vec![],
        balance: Default::default(),
    }
}
