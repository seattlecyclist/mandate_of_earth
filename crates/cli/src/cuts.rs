//! `moe cuts`: search for starting cuts of a real map where every bloc has about the
//! same chance to win, and store the most even few in the map file. Matches with
//! that many blocs then play on one of them (picked by seed) instead of cutting the
//! map at match start. Rerun whenever the balance rules change.

use crate::balance::{self, Opts};
use crate::seats::Seat;
use crate::Res;
use mandate_engine::blocs::{hops, partition, partition_around};
use mandate_engine::{Map, Tuning};
use mandate_types::{CutData, MapBalance, MapData};
use std::sync::Arc;

/// What to search.
pub struct Search {
    /// The map as stored (its existing cuts are ignored and replaced).
    pub data: MapData,
    /// Blocs per match.
    pub blocs: usize,
    /// Random cuts to try, besides the ones the engine makes by itself.
    pub candidates: usize,
    /// Matches per cut in the first round; finalists play four times as many more.
    pub matches: u64,
    /// Cuts to keep.
    pub keep: usize,
    /// Seat pool, rotated through the blocs.
    pub pool: Vec<Seat>,
    /// Constants under test.
    pub tuning: Arc<Tuning>,
    /// Seed for picking candidate centres.
    pub seed: u64,
    /// Refinement steps per finalist: move one border region from the bloc that wins most
    /// to a neighbour that wins less, kept when the spread shrinks.
    pub refine: usize,
}

/// One scored cut.
pub struct Scored {
    /// Owning bloc of every region.
    pub owner: Vec<u8>,
    /// Win rate of each bloc.
    pub wins: Vec<f64>,
    /// Capital region name of each bloc.
    pub names: Vec<String>,
    /// Matches played on it.
    pub played: u64,
}

impl Scored {
    /// Highest minus lowest win rate.
    pub fn spread(&self) -> f64 {
        let max = self.wins.iter().copied().fold(0.0, f64::max);
        let min = self.wins.iter().copied().fold(1.0, f64::min);
        max - min
    }
}

/// splitmix64: a small deterministic generator for picking centres.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Candidate cuts: the engine's own cuts for a few seeds, then cuts grown around
/// random centres drawn from the most populous regions, at least two hops apart.
fn candidates(map: &Map, s: &Search) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let push = |o: Vec<u8>, out: &mut Vec<Vec<u8>>| {
        let used = o.iter().copied().max().map_or(0, |m| m as usize + 1);
        if used == s.blocs && !out.contains(&o) {
            out.push(o);
        }
    };
    for seed in 0..8 {
        push(partition(map, seed, s.blocs), &mut out);
    }
    let mut by_pop: Vec<u16> = (0..map.len() as u16).collect();
    by_pop.sort_by_key(|&i| (std::cmp::Reverse(map.regions[i as usize].population), i));
    let top = &by_pop[..map.len().min(s.blocs * 8)];
    let dist: Vec<Vec<u16>> = top.iter().map(|&c| hops(map, c)).collect();
    let mut rng = s.seed ^ 0x6375_7473;
    let mut tries = 0;
    while out.len() < s.candidates + 8 && tries < s.candidates * 50 {
        tries += 1;
        let mut pick: Vec<usize> = Vec::new();
        for _ in 0..s.blocs * 20 {
            let k = (next(&mut rng) % top.len() as u64) as usize;
            if pick.iter().all(|&p| dist[p][top[k] as usize] >= 2) {
                pick.push(k);
            }
            if pick.len() == s.blocs {
                break;
            }
        }
        if pick.len() == s.blocs {
            let centres: Vec<u16> = pick.iter().map(|&k| top[k]).collect();
            push(partition_around(map, &centres), &mut out);
        }
    }
    out
}

fn score(map: &Map, owner: &[u8], s: &Search, matches: u64, seed0: u64) -> Res<Scored> {
    let mut m = map.clone();
    m.cuts = vec![owner.to_vec()];
    let rows = balance::simulate(&Opts {
        maps: vec![(String::new(), Arc::new(m))],
        pool: s.pool.clone(),
        blocs: s.blocs,
        matches,
        seed0,
        tuning: s.tuning.clone(),
    })?;
    let mut wins = vec![0.0; s.blocs];
    for r in &rows {
        for (b, x) in r.blocs.iter().enumerate() {
            if x.place == 1 {
                wins[b] += 1.0 / rows.len() as f64;
            }
        }
    }
    let names = rows
        .first()
        .map(|r| r.blocs.iter().map(|x| x.capital.clone()).collect())
        .unwrap_or_default();
    Ok(Scored {
        owner: owner.to_vec(),
        wins,
        names,
        played: matches,
    })
}

/// The region a bloc's capital would be: its largest city (as `Match::new` picks it).
fn capital(map: &Map, owner: &[u8], b: u8) -> Option<usize> {
    (0..map.len())
        .filter(|&i| owner[i] == b)
        .max_by_key(|&i| (map.regions[i].largest_city, std::cmp::Reverse(i)))
}

/// Whether bloc `b` stays one piece (by land borders) without region `skip`.
fn connected_without(map: &Map, owner: &[u8], b: u8, skip: usize) -> bool {
    let members: Vec<usize> = (0..map.len())
        .filter(|&i| owner[i] == b && i != skip)
        .collect();
    let Some(&start) = members.first() else {
        return false;
    };
    let mut seen = vec![false; map.len()];
    let mut todo = vec![start];
    seen[start] = true;
    let mut reached = 1;
    while let Some(i) = todo.pop() {
        for &j in &map.borders[i] {
            let j = j as usize;
            if j != skip && !seen[j] && owner[j] == b {
                seen[j] = true;
                reached += 1;
                todo.push(j);
            }
        }
    }
    reached == members.len()
}

/// Hill-climb one cut on the same seeds it was scored on: hand a border region of the
/// bloc that wins most to its least winning neighbour bloc, keeping the move when the
/// spread shrinks. Finer maps have many such small moves to choose from.
fn refine(map: &Map, c: &mut Scored, s: &Search) -> Res<()> {
    let mut rng = s.seed ^ 0x7265_6669;
    for _ in 0..s.refine {
        let top = (0..s.blocs)
            .max_by(|&a, &b| c.wins[a].total_cmp(&c.wins[b]))
            .unwrap_or(0) as u8;
        let caps: Vec<Option<usize>> = (0..s.blocs as u8)
            .map(|b| capital(map, &c.owner, b))
            .collect();
        let mut moves: Vec<(usize, u8)> = Vec::new();
        for i in 0..map.len() {
            if c.owner[i] != top || caps[top as usize] == Some(i) {
                continue;
            }
            for &j in &map.borders[i] {
                let to = c.owner[j as usize];
                if to != top && !moves.contains(&(i, to)) {
                    moves.push((i, to));
                }
            }
        }
        // Prefer handing land to the weakest neighbour; among those, pick one at random.
        let weakest = moves
            .iter()
            .map(|&(_, to)| c.wins[to as usize])
            .fold(f64::MAX, f64::min);
        moves.retain(|&(i, to)| {
            c.wins[to as usize] <= weakest && connected_without(map, &c.owner, top, i)
        });
        if moves.is_empty() {
            break;
        }
        let (i, to) = moves[(next(&mut rng) % moves.len() as u64) as usize];
        let mut owner = c.owner.clone();
        owner[i] = to;
        if (0..s.blocs as u8)
            .map(|b| capital(map, &owner, b))
            .collect::<Vec<_>>()
            != caps
        {
            continue; // the move would change a capital: a different cut, not a nudge
        }
        let tried = score(map, &owner, s, s.matches * 2, 1)?;
        if tried.spread() < c.spread() {
            *c = tried;
        }
    }
    Ok(())
}

/// Score every candidate, play the closest ones again for longer, keep the most even.
pub fn search(s: &Search) -> Res<Vec<Scored>> {
    let mut data = s.data.clone();
    data.cuts.clear();
    let map = Map::load(&data).map_err(|e| e.to_string())?;
    let mut scored = candidates(&map, s)
        .iter()
        .map(|o| score(&map, o, s, s.matches, 1))
        .collect::<Res<Vec<_>>>()?;
    let by_spread = |v: &mut Vec<Scored>| v.sort_by(|a, b| a.spread().total_cmp(&b.spread()));
    by_spread(&mut scored);
    scored.truncate(s.keep * 3);
    for c in &mut scored {
        refine(&map, c, s)?;
    }
    for c in &mut scored {
        // Fresh seeds, then pool with the first round.
        let more = score(&map, &c.owner, s, s.matches * 4, 1_000_001)?;
        let total = (c.played + more.played) as f64;
        for b in 0..s.blocs {
            c.wins[b] = (c.wins[b] * c.played as f64 + more.wins[b] * more.played as f64) / total;
        }
        c.played += more.played;
    }
    by_spread(&mut scored);
    scored.truncate(s.keep);
    Ok(scored)
}

/// The kept cuts as map data, by region id.
pub fn to_data(data: &MapData, kept: &[Scored], blocs: usize) -> Vec<CutData> {
    kept.iter()
        .map(|c| CutData {
            blocs: (0..blocs as u8)
                .map(|b| {
                    data.regions
                        .iter()
                        .zip(&c.owner)
                        .filter(|(_, &o)| o == b)
                        .map(|(r, _)| r.id.clone())
                        .collect()
                })
                .collect(),
            spread: (c.spread() * 1000.0).round() / 1000.0,
        })
        .collect()
}

/// A short table of the kept cuts.
pub fn render(kept: &[Scored]) -> String {
    let mut out = String::from(
        "| Cut | Matches | Win spread | Blocs (capital: win rate) |\n|---|---|---|---|\n",
    );
    for (i, c) in kept.iter().enumerate() {
        let blocs: Vec<String> = c
            .names
            .iter()
            .zip(&c.wins)
            .map(|(n, w)| format!("{n} {:.0}%", w * 100.0))
            .collect();
        out += &format!(
            "| {} | {} | {:.0} pts | {} |\n",
            i + 1,
            c.played,
            c.spread() * 100.0,
            blocs.join(", ")
        );
    }
    out
}

/// The map file's text with its `cuts` replaced, leaving every other byte as it was
/// (re-serializing the whole map would perturb the last digit of some numbers).
pub fn splice(text: &str, cuts: &[CutData], balance: &MapBalance) -> Res<String> {
    // Everything before the first of the trailing fields this rewrites.
    let tail = ["\n  \"cuts\": ", "\n  \"balance\": "]
        .iter()
        .filter_map(|k| text.find(k))
        .min();
    let body = match tail {
        Some(i) => text[..i].trim_end().trim_end_matches(','),
        None => text
            .trim_end()
            .strip_suffix('}')
            .ok_or("map file does not end with }")?
            .trim_end(),
    };
    let mut out = body.to_string();
    let mut field = |k: &str, json: String| {
        out += &format!(",\n  \"{k}\": {}", json.replace('\n', "\n  "));
    };
    if !cuts.is_empty() {
        field(
            "cuts",
            serde_json::to_string_pretty(cuts).map_err(|e| e.to_string())?,
        );
    }
    if !balance.is_default() {
        field(
            "balance",
            serde_json::to_string_pretty(balance).map_err(|e| e.to_string())?,
        );
    }
    Ok(out + "\n}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_replaces_only_the_cuts() {
        let text = "{\n  \"id\": \"x\",\n  \"links\": [\n    1.0000000000000002\n  ]\n}\n";
        let cut = CutData {
            blocs: vec![vec![], vec![]],
            spread: 0.05,
        };
        let plain = MapBalance::default();
        let one = splice(text, std::slice::from_ref(&cut), &plain).unwrap();
        assert!(one.starts_with(
            "{\n  \"id\": \"x\",\n  \"links\": [\n    1.0000000000000002\n  ],\n  \"cuts\": ["
        ));
        assert!(serde_json::from_str::<serde_json::Value>(&one).is_ok());
        // Writing again replaces the cuts rather than adding a second key; no cuts restores the text.
        let two = splice(&one, &[cut.clone(), cut.clone()], &plain).unwrap();
        assert_eq!(two.matches("\"cuts\"").count(), 1);
        assert_eq!(splice(&two, &[], &plain).unwrap(), text);
        // A map's balance is kept after its cuts, once, and survives a rewrite.
        let tuned = MapBalance {
            dominion: 1.5,
            ..plain
        };
        let three = splice(
            &splice(&two, std::slice::from_ref(&cut), &tuned).unwrap(),
            &[cut],
            &tuned,
        )
        .unwrap();
        assert_eq!(three.matches("\"balance\"").count(), 1);
        let back: MapData = serde_json::from_str(&format!(
            "{}{}",
            "{\"id\":\"x\",\"name\":\"x\",\"regions\":[],",
            three
                .split_once("\"cuts\"")
                .map(|(_, r)| format!("\"cuts\"{r}"))
                .unwrap()
        ))
        .unwrap();
        assert_eq!(back.balance, tuned);
        assert_eq!(splice(&three, &[], &plain).unwrap(), text);
    }
}
