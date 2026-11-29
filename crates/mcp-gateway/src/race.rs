//! The victory race for `get_moment`: each seat's progress on the five paths,
//! what blocks each path (`path_notes`), and a plain warning when a rival is
//! close to winning.

use mandate_types::{PublicBloc, SeatId};
use serde_json::{json, Value};

/// The paths in the order `PublicBloc::progress` holds them.
pub const PATHS: [&str; 5] = ["dominion", "ascendancy", "renown", "prosperity", "concord"];
/// Progress (permille) at which a rival counts as a threat.
pub const THREAT_AT: u16 = 800;

fn title(path: &str) -> String {
    let mut c = path.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

fn best(b: &PublicBloc) -> (usize, u16) {
    b.progress
        .iter()
        .copied()
        .enumerate()
        .max_by_key(|(i, p)| (*p, std::cmp::Reverse(*i)))
        .unwrap_or((0, 0))
}

fn share(permille: u16) -> f64 {
    f64::from(permille.min(1000)) / 1000.0
}

/// `race` rows, in placing order, and the `threat` line when a living rival's best
/// path is at or past [`THREAT_AT`]. Empty blocs give an empty race and no threat.
pub fn race(blocs: &[PublicBloc], me: &SeatId) -> (Value, Option<String>) {
    let mut rows: Vec<&PublicBloc> = blocs.iter().collect();
    rows.sort_by_key(|b| b.place);
    let race = rows
        .iter()
        .map(|b| {
            let (i, p) = best(b);
            let by: serde_json::Map<String, Value> = PATHS
                .iter()
                .zip(b.progress)
                .map(|(k, v)| ((*k).to_owned(), json!(share(v))))
                .collect();
            let mut row = json!({
                "seat": b.seat.0,
                "name": b.name,
                "you": b.seat == *me,
                "place": b.place,
                "path": PATHS[i],
                "progress": share(p),
                "progress_by_path": by,
                "stages": b.stages,
                "alive": b.alive,
            });
            // What blocks each path, in the engine's words (one line per path).
            if !b.path_notes.is_empty() {
                row["path_notes"] = json!(b.path_notes);
            }
            row
        })
        .collect();
    let mut close: Vec<(u16, String)> = blocs
        .iter()
        .filter(|b| b.seat != *me && b.alive)
        .filter_map(|b| {
            let (i, p) = best(b);
            (p >= THREAT_AT).then(|| {
                let pct = (u32::from(p.min(1000)) + 5) / 10;
                (
                    p,
                    format!(
                        "{} ({}) is {pct}% of the way to {}",
                        b.seat.0,
                        b.name,
                        title(PATHS[i])
                    ),
                )
            })
        })
        .collect();
    close.sort_by_key(|(p, _)| std::cmp::Reverse(*p));
    let threat = (!close.is_empty()).then(|| {
        let who: Vec<String> = close.into_iter().map(|(_, s)| s).collect();
        format!(
            "{}: plan how to stop it this moment (rules: \"Stopping a rival\").",
            who.join("; ")
        )
    });
    (Value::Array(race), threat)
}
