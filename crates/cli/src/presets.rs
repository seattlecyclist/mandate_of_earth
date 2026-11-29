//! The EarthCiv Play extension's setup, replayed locally: bloc 0 is the player with one strategy
//! preset, the other blocs are house presets, and the house Conqueror declares war on the player
//! in season 8. Presets are copied from `web/earthciv-plugin/strategies.js`; keep them in step.

use crate::{maps, Res};
use mandate_engine::{Match, MomentInput, PolicyInput, Tuning};
use std::sync::Arc;

/// `(name, policy JSON)` in the plugin's order.
pub const PRESETS: [(&str, &str); 4] = [
    (
        "builder",
        r#"{"weights":{"invest":0.5,"found":0.2,"link":0.2,"care":0.1},"sector_focus":["making","know"]}"#,
    ),
    (
        "trader",
        r#"{"weights":{"link":0.5,"invest":0.3,"care":0.2},"sector_focus":["trade"],"fund_bid":"return"}"#,
    ),
    (
        "fortress",
        r#"{"weights":{"fortify":0.4,"care":0.4,"invest":0.2},"reserve":0.3}"#,
    ),
    (
        "conqueror",
        r#"{"weights":{"military":0.7,"invest":0.3},"sector_focus":["making"]}"#,
    ),
];
const HOUSE_ORDER: [usize; 4] = [0, 2, 1, 3]; // builder, fortress, trader, conqueror, as the plugin lists them

/// One finished match from the player's seat.
pub struct Result {
    /// Preset the player chose.
    pub preset: usize,
    /// Player's final placing (1 = won).
    pub place: u8,
    /// Player's final score.
    pub score: f64,
    /// How the match ended.
    pub path: String,
    /// True if the player's own bloc won by an early victory.
    pub won_early: bool,
}

/// Play one match with the player on `preset`. `war` turns the house Conqueror's season-8 attack on or off.
pub fn play(
    map: &Arc<mandate_engine::Map>,
    t: &Arc<Tuning>,
    seed: u64,
    preset: usize,
    war: bool,
    defend: f64,
) -> Res<Result> {
    let mut m = Match::new(map.clone(), t.clone(), seed, 4).map_err(|e| e.to_string())?;
    let mut conqueror = None;
    for b in 0..4 {
        let p = if b == 0 {
            preset
        } else {
            HOUSE_ORDER[(b + 2) % 4]
        };
        if b != 0 && p == 3 {
            conqueror = Some(b);
        }
        let mut input: PolicyInput =
            serde_json::from_str(PRESETS[p].1).map_err(|e| e.to_string())?;
        if b == 0 && p != 3 && defend > 0.0 {
            input.weights.insert("military".into(), defend);
            // Garrison the four richest regions the player starts with.
            let mut mine: Vec<usize> = (0..m.map().len())
                .filter(|&i| m.state().regions[i].owner == 0)
                .collect();
            mine.sort_by_key(|&i| std::cmp::Reverse(m.state().regions[i].output));
            input.hold = mine
                .iter()
                .take(4)
                .map(|&i| m.map().regions[i].id.0.clone())
                .collect();
        }
        m.set_policy(b, &input).map_err(|e| e.to_string())?;
    }
    while !m.is_over() {
        if war && m.state().season == 8 {
            if let Some(h) = conqueror.filter(|&h| !m.state().at_war(h, 0)) {
                let _ = m.apply(h, MomentInput::DeclareWar { target: 0 });
            }
        }
        m.step().map_err(|e| e.to_string())?;
    }
    let st = m.standings();
    let me = st.iter().find(|s| s.bloc == 0).ok_or("no standing")?;
    let out = m.outcome();
    Ok(Result {
        preset,
        place: me.place,
        score: me.score.to_f64(),
        path: out.map_or("Score".into(), |o| format!("{:?}", o.path)),
        won_early: out.is_some_and(|o| o.winner == 0),
    })
}

/// Run every preset on every map for `n` seeds each and render a markdown table.
pub fn report(
    maps_: &[String],
    n: u64,
    seed0: u64,
    t: Arc<Tuning>,
    war: bool,
    defend: f64,
) -> Res<String> {
    let mut o = format!("# Player presets vs house presets\n\nBloc 0 plays the preset; house Conqueror attacks in season 8: {war}; the player's non-Conqueror preset gets military weight {defend} and garrisons its four richest regions (0 = off). {n} matches per preset per map.\n\n| Map | Preset | Win | Top 2 | Mean place | Mean score | Negative score | Early wins |\n|---|---|---|---|---|---|---|---|\n");
    for name in maps_ {
        let map = maps::load(name)?;
        for (pi, (pn, _)) in PRESETS.iter().enumerate() {
            let rs = (0..n)
                .map(|i| play(&map, &t, seed0 + i, pi, war, defend))
                .collect::<Res<Vec<_>>>()?;
            let c = |f: &dyn Fn(&Result) -> bool| {
                100.0 * rs.iter().filter(|r| f(r)).count() as f64 / n as f64
            };
            let mean = |f: &dyn Fn(&Result) -> f64| rs.iter().map(f).sum::<f64>() / n as f64;
            o += &format!(
                "| {name} | {pn} | {:.0}% | {:.0}% | {:.2} | {:.1} | {:.0}% | {:.0}% |\n",
                c(&|r| r.place == 1),
                c(&|r| r.place <= 2),
                mean(&|r| r.place as f64),
                mean(&|r| r.score),
                c(&|r| r.score < 0.0),
                c(&|r| r.won_early)
            );
        }
    }
    Ok(o)
}
