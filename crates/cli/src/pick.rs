//! Find matches worth watching: wars, lead changes, a close and late finish.

use crate::balance::Opts;
use crate::land::Land;
use crate::seats::{self, Seat};
use crate::{cmd, Res};
use mandate_engine::{Match, MatchLog};

/// A candidate match and why it reads well.
pub struct Pick {
    /// Interest score; higher reads better.
    pub rating: f64,
    /// Index of the map in [`Opts::maps`].
    pub map: usize,
    /// Match seed.
    pub seed: u64,
    /// Seats by bloc.
    pub seats: Vec<String>,
    /// How it ended.
    pub ending: String,
    /// Times the leader changed.
    pub lead_changes: u32,
    /// Wars declared.
    pub wars: usize,
    /// Land that changed hands.
    pub land: Land,
    /// Seasons played.
    pub seasons: u32,
    /// Score gap between first and second at the end.
    pub gap: f64,
    /// Full log, for replay.
    pub log: MatchLog,
}

fn one(o: &Opts, i: u64) -> Res<Pick> {
    let map = i as usize % o.maps.len();
    let seed = o.seed0 + i;
    let seats: Vec<Seat> = (0..o.blocs)
        .map(|b| o.pool[(b + i as usize) % o.pool.len()])
        .collect();
    let mut m = Match::new(o.maps[map].1.clone(), o.tuning.clone(), seed, o.blocs)
        .map_err(|e| e.to_string())?;
    let (mut leader, mut changes) = (u8::MAX, 0u32);
    let mut land = Land::default();
    seats::play_with(&mut m, &seats, |m, ev| {
        land.add(m, ev);
        let l = m
            .standings()
            .iter()
            .find(|s| s.place == 1)
            .map_or(0, |s| s.bloc);
        changes += (leader != u8::MAX && l != leader) as u32;
        leader = l;
    })?;
    let st = m.standings();
    let gap = st
        .first()
        .zip(st.get(1))
        .map_or(0.0, |(a, b)| a.score.to_f64() - b.score.to_f64());
    let (wars, _, _) = cmd::activity(m.log());
    let seasons = m.state().season;
    let ending = m
        .outcome()
        .map_or("Score".to_string(), |x| format!("{:?}", x.path));
    // Reward a map that moves (regions changing hands, capitals under threat), lead changes and a
    // late finish; punish blowouts, early conquests and matches where nothing changes hands.
    let moved = land.moved();
    let rating = 2.0 * changes.min(6) as f64
        + wars.min(4) as f64
        + 0.5 * moved.min(16) as f64
        + 1.5 * land.capital_assaults.min(4) as f64
        + 0.5 * land.moving_seasons.min(10) as f64
        - if moved == 0 { 10.0 } else { 0.0 }
        + if seasons >= 30 { 3.0 } else { 0.0 }
        - gap.abs() / 5.0
        + if ending == "Dominion" && seasons < 15 {
            -6.0
        } else {
            0.0
        };
    Ok(Pick {
        rating,
        map,
        seed,
        seats: seats.iter().map(|s| s.name()).collect(),
        ending,
        lead_changes: changes,
        wars,
        land,
        seasons,
        gap,
        log: m.log().clone(),
    })
}

/// Score `o.matches` matches and return the best `top`, best first.
pub fn find(o: &Opts, top: usize) -> Res<Vec<Pick>> {
    let mut v = (0..o.matches).map(|i| one(o, i)).collect::<Res<Vec<_>>>()?;
    v.sort_by(|a, b| b.rating.total_cmp(&a.rating).then(a.seed.cmp(&b.seed)));
    v.truncate(top);
    Ok(v)
}
