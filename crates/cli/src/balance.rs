//! Many scripted matches in a row: the raw material of a balance report.

use crate::land::Land;
use crate::seats::{self, Seat};
use crate::{cmd, Res};
use mandate_engine::{Map, Match, Tuning};
use serde::Serialize;
use std::sync::Arc;

/// What to simulate.
pub struct Opts {
    /// Named maps; matches rotate through them.
    pub maps: Vec<(String, Arc<Map>)>,
    /// Seats to rotate through; each match takes `blocs` of them in turn.
    pub pool: Vec<Seat>,
    /// Blocs per match.
    pub blocs: usize,
    /// Number of matches.
    pub matches: u64,
    /// Seed of the first match.
    pub seed0: u64,
    /// Constants under test.
    pub tuning: Arc<Tuning>,
}

/// One bloc's part in one match.
#[derive(Debug, Clone, Serialize)]
pub struct Seated {
    /// Seat name.
    pub seat: String,
    /// Final placing, 1 to n.
    pub place: u8,
    /// Final score.
    pub score: f64,
    /// Score parts: growth, wellbeing, resilience, pledges (before weighting).
    pub parts: [f64; 4],
    /// Rank of its starting output among the blocs (1 = richest).
    pub start_rank: u8,
    /// Its share of the map's output at the start.
    pub start_share: f64,
    /// Name of its starting capital region.
    pub capital: String,
}

/// One finished match.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// Index of the map in [`Opts::maps`].
    pub map: usize,
    /// Match seed.
    pub seed: u64,
    /// How it ended: a victory path or `Score`.
    pub path: String,
    /// Seasons played.
    pub seasons: u32,
    /// Wars declared.
    pub wars: usize,
    /// Offers made.
    pub offers: usize,
    /// Offers accepted.
    pub accepted: usize,
    /// Land that changed hands.
    pub land: Land,
    /// Blocs in bloc order.
    pub blocs: Vec<Seated>,
}

fn one(o: &Opts, i: u64) -> Res<Row> {
    let map = i as usize % o.maps.len();
    let seed = o.seed0 + i;
    let seats: Vec<Seat> = (0..o.blocs)
        .map(|b| o.pool[(b + i as usize) % o.pool.len()])
        .collect();
    let mut m = Match::new(o.maps[map].1.clone(), o.tuning.clone(), seed, o.blocs)
        .map_err(|e| e.to_string())?;
    let out: Vec<f64> = (0..o.blocs)
        .map(|b| m.state().bloc_output(b).to_f64())
        .collect();
    let total: f64 = out.iter().sum();
    let rank = |b: usize| {
        1 + out
            .iter()
            .enumerate()
            .filter(|(k, v)| **v > out[b] || (**v == out[b] && *k < b))
            .count()
    };
    // Where each bloc starts: its capital region (the map's adjacency includes corridors, so border counts say little).
    let pos: Vec<String> = (0..o.blocs)
        .map(|b| {
            m.map().regions[m.state().blocs[b].home_capital as usize]
                .name
                .clone()
        })
        .collect();
    let mut land = Land::default();
    seats::play_with(&mut m, &seats, |m, ev| land.add(m, ev))?;
    let (wars, offers, accepted) = cmd::activity(m.log());
    let st = m.standings();
    let blocs = (0..o.blocs)
        .map(|b| {
            let s = st
                .iter()
                .find(|s| s.bloc as usize == b)
                .expect("every bloc is placed");
            Seated {
                seat: seats[b].name(),
                place: s.place,
                score: s.score.to_f64(),
                parts: [s.growth, s.wellbeing, s.resilience, s.pledges].map(|x| x.to_f64()),
                start_rank: rank(b) as u8,
                start_share: out[b] / total,
                capital: pos[b].clone(),
            }
        })
        .collect();
    let path = m
        .outcome()
        .map_or("Score".to_string(), |x| format!("{:?}", x.path));
    Ok(Row {
        map,
        seed,
        path,
        seasons: m.state().season,
        wars,
        offers,
        accepted,
        land,
        blocs,
    })
}

/// Play every match, spread over the machine's cores. Rows come back in match order.
pub fn simulate(o: &Opts) -> Res<Vec<Row>> {
    if o.pool.is_empty() || o.maps.is_empty() || o.blocs < 2 {
        return Err("balance needs a seat pool, a map and at least 2 blocs".into());
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()) as u64;
    let mut rows: Vec<(u64, Row)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|t| {
                s.spawn(move || {
                    (t..o.matches)
                        .step_by(threads as usize)
                        .map(|i| one(o, i).map(|r| (i, r)))
                        .collect::<Res<Vec<_>>>()
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().map_err(|_| "worker panicked".to_string())?)
            .collect::<Res<Vec<_>>>()
    })?
    .into_iter()
    .flatten()
    .collect();
    rows.sort_by_key(|r| r.0);
    Ok(rows.into_iter().map(|r| r.1).collect())
}
