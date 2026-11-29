//! A synthetic corpus: scripted matches recorded in the archive's own format,
//! so the evals run in CI without any real player's data.

use crate::case::{Case, SeatCase};
use crate::Res;
use mandate_cli::seats::{self, Seat};
use mandate_engine::{Map, Match, Tuning};
use mandate_types::SeatKind;
use std::sync::Arc;

const NAMES: [&str; 8] = [
    "red", "blue", "green", "gold", "violet", "teal", "amber", "slate",
];

/// Seats rotated through, like the balance report.
pub const POOL: [&str; 5] = [
    "industrialist",
    "steward",
    "connector",
    "opportunist",
    "scholar",
];

/// Play one scripted match and record it. Every fourth match seats a
/// stand-in "player" in seat 0 (played by a persona, logged as a player), so
/// evals exercise the logged-input path that real players take.
pub fn case(map: &Arc<Map>, tuning: &Arc<Tuning>, seed: u64, blocs: usize) -> Res<Case> {
    let picks: Vec<&str> = (0..blocs)
        .map(|b| POOL[(b + seed as usize) % POOL.len()])
        .collect();
    let seats: Vec<Seat> = picks.iter().map(|p| Seat::parse(p)).collect::<Res<_>>()?;
    let mut m = Match::new(map.clone(), tuning.clone(), seed, blocs).map_err(|e| e.to_string())?;
    seats::play(&mut m, &seats)?;
    let player = seed.is_multiple_of(4);
    Ok(Case {
        match_id: format!("synth-{}-{seed}", map.id),
        country: map.id.clone(),
        seats: picks
            .iter()
            .enumerate()
            .map(|(b, p)| SeatCase {
                seat: NAMES[b].into(),
                kind: if player && b == 0 {
                    SeatKind::PlayerMcp
                } else {
                    SeatKind::House
                },
                persona: (!(player && b == 0)).then(|| p.to_string()),
                player: (player && b == 0).then(|| format!("psynth{seed}")),
                player_key: None,
            })
            .collect(),
        moments: vec![],
        engine: m.log().clone(),
        build: "synthetic".into(),
        tuning: Some((**tuning).clone()),
        outcome: m.outcome(),
        standings: m.standings(),
        feedback: Default::default(),
    })
}

/// `n` matches from `seed0`, rotating through `maps`.
pub fn corpus(
    maps: &[Arc<Map>],
    tuning: &Arc<Tuning>,
    seed0: u64,
    n: u64,
    blocs: usize,
) -> Res<Vec<Case>> {
    (0..n)
        .map(|i| case(&maps[i as usize % maps.len()], tuning, seed0 + i, blocs))
        .collect()
}
