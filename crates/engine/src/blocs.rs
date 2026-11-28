//! Cutting the map into blocs with near-equal population (spec §3: each within
//! ±10% of the others where the map allows), seeded by the match seed.

use crate::fixed::Fx;
use crate::map::Map;
use crate::rng::{Rng, Stream};
use std::collections::VecDeque;

/// Hop distances from `src` over the adjacency graph (`u16::MAX` = unreachable).
pub fn hops(map: &Map, src: u16) -> Vec<u16> {
    let mut d = vec![u16::MAX; map.len()];
    let mut q = VecDeque::new();
    d[src as usize] = 0;
    q.push_back(src);
    while let Some(i) = q.pop_front() {
        for &j in &map.adj[i as usize] {
            if d[j as usize] == u16::MAX {
                d[j as usize] = d[i as usize] + 1;
                q.push_back(j);
            }
        }
    }
    d
}

/// Assign each region to one of `n` blocs. Deterministic in `(map, seed, n)`.
///
/// Seeds are spread out (each new seed is the region farthest from the existing
/// ones), then the least-populous bloc repeatedly claims a bordering region,
/// then border regions move from the largest to the smallest bloc while that
/// narrows the spread and keeps the giver connected.
pub fn partition(map: &Map, seed: u64, n: usize) -> Vec<u8> {
    let len = map.len();
    let mut rng = Rng::stream(seed, 0, Stream::Setup);
    let mut owner = vec![u8::MAX; len];
    let mut pop = vec![Fx::ZERO; n];
    let mut dist = vec![u16::MAX; len];
    let mut first = rng.below(len as u64) as u16;
    for b in 0..n {
        if b > 0 {
            // Farthest unowned region from all seeds; ties go to the lowest index.
            first = (0..len as u16)
                .filter(|&i| owner[i as usize] == u8::MAX)
                .max_by_key(|&i| (dist[i as usize], std::cmp::Reverse(i)))
                .unwrap_or(0);
        }
        owner[first as usize] = b as u8;
        pop[b] += map.regions[first as usize].population;
        for (i, h) in hops(map, first).into_iter().enumerate() {
            dist[i] = dist[i].min(h);
        }
    }
    // Grow: the smallest bloc with a frontier takes its most-populous frontier region
    // that keeps it under the mean; otherwise its least-populous one.
    loop {
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&b| (pop[b], b));
        let mut claimed = false;
        for &b in &order {
            let mut best: Option<u16> = None;
            for i in 0..len {
                if owner[i] != b as u8 {
                    continue;
                }
                for &j in &map.adj[i] {
                    if owner[j as usize] == u8::MAX
                        && best.is_none_or(|k| {
                            map.regions[j as usize].population < map.regions[k as usize].population
                        })
                    {
                        best = Some(j);
                    }
                }
            }
            if let Some(j) = best {
                owner[j as usize] = b as u8;
                pop[b] += map.regions[j as usize].population;
                claimed = true;
                break;
            }
        }
        if !claimed {
            break;
        }
    }
    // Islands nobody could reach go to the smallest bloc.
    for i in 0..len {
        if owner[i] == u8::MAX {
            let b = (0..n).min_by_key(|&b| (pop[b], b)).unwrap_or(0);
            owner[i] = b as u8;
            pop[b] += map.regions[i].population;
        }
    }
    rebalance(map, &mut owner, &mut pop);
    owner
}

fn spread(pop: &[Fx]) -> Fx {
    let max = pop.iter().copied().max().unwrap_or_default();
    let min = pop.iter().copied().min().unwrap_or_default();
    max - min
}

fn connected_without(map: &Map, owner: &[u8], b: u8, skip: usize) -> bool {
    let Some(start) = (0..owner.len()).find(|&i| i != skip && owner[i] == b) else {
        return false;
    };
    let total = owner
        .iter()
        .enumerate()
        .filter(|(i, &o)| *i != skip && o == b)
        .count();
    let mut seen = vec![false; owner.len()];
    let mut q = VecDeque::from([start]);
    seen[start] = true;
    let mut count = 1;
    while let Some(i) = q.pop_front() {
        for &j in &map.adj[i] {
            let j = j as usize;
            if j != skip && !seen[j] && owner[j] == b {
                seen[j] = true;
                count += 1;
                q.push_back(j);
            }
        }
    }
    count == total
}

fn rebalance(map: &Map, owner: &mut [u8], pop: &mut [Fx]) {
    for _ in 0..map.len() * 2 {
        let cur = spread(pop);
        let mut best: Option<(Fx, usize, u8)> = None;
        for i in 0..owner.len() {
            let from = owner[i];
            for &j in &map.adj[i] {
                let to = owner[j as usize];
                if to == from {
                    continue;
                }
                let p = map.regions[i].population;
                let mut trial = pop.to_vec();
                trial[from as usize] -= p;
                trial[to as usize] += p;
                let s = spread(&trial);
                if s < cur
                    && best.is_none_or(|(bs, _, _)| s < bs)
                    && connected_without(map, owner, from, i)
                {
                    best = Some((s, i, to));
                }
            }
        }
        let Some((_, i, to)) = best else { break };
        let p = map.regions[i].population;
        pop[owner[i] as usize] -= p;
        pop[to as usize] += p;
        owner[i] = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmap;

    #[test]
    fn blocs_are_balanced_and_deterministic() {
        let map = Map::load(&testmap::grid(10, 8, 3)).unwrap();
        for seed in 0..20 {
            let a = partition(&map, seed, 4);
            assert_eq!(a, partition(&map, seed, 4));
            let mut pop = [Fx::ZERO; 4];
            for (i, &o) in a.iter().enumerate() {
                pop[o as usize] += map.regions[i].population;
            }
            let mean = pop.iter().copied().sum::<Fx>() / Fx::int(4);
            for p in pop {
                let dev = ((p - mean) / mean).abs();
                assert!(dev <= Fx::ratio(10, 100), "seed {seed}: {pop:?}");
            }
        }
    }
}
