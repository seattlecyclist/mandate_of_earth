//! The balance report: tables of what the simulated matches showed, with flags
//! where a number says the game is lopsided. Pure function of the rows.

use crate::balance::Row;
use std::collections::BTreeMap;
use std::fmt::Write;

/// Share of matches one path may take before it is flagged as dominant.
const DOMINANT: f64 = 0.40;
/// A path below this share is flagged as nearly unreachable.
const RARE: f64 = 0.03;
/// A seat or start rank may win this many times its fair share before it is flagged.
const LOPSIDED: f64 = 1.5;

fn pct(n: usize, d: usize) -> f64 {
    if d == 0 {
        0.0
    } else {
        100.0 * n as f64 / d as f64
    }
}

/// Render markdown. `maps` are the map names, in the order rows refer to them.
pub fn render(rows: &[Row], maps: &[String]) -> String {
    let n = rows.len();
    let mut o = String::new();
    let seasons = rows.iter().map(|r| r.seasons as f64).sum::<f64>() / n.max(1) as f64;
    let _ = writeln!(
        o,
        "# Balance report\n\n{n} matches on {} map(s), mean length {seasons:.1} seasons.\n",
        maps.len()
    );

    let mut paths: BTreeMap<&str, usize> = BTreeMap::new();
    for r in rows {
        *paths.entry(&r.path).or_default() += 1;
    }
    let _ = writeln!(
        o,
        "## How matches end\n\n| Path | Share | Flag |\n|---|---|---|"
    );
    for (p, c) in &paths {
        let s = pct(*c, n) / 100.0;
        let flag = if s > DOMINANT && *p != "Score" {
            "DOMINANT"
        } else if s < RARE && *p != "Score" {
            "nearly unreachable"
        } else {
            ""
        };
        let _ = writeln!(o, "| {p} | {:.1}% | {flag} |", s * 100.0);
    }
    for p in ["Dominion", "Ascendancy", "Renown", "Prosperity", "Concord"] {
        if !paths.contains_key(p) {
            let _ = writeln!(o, "| {p} | 0.0% | nearly unreachable |");
        }
    }

    // How long matches last, and how often one aggressor routs the field early.
    let mut len: Vec<u32> = rows.iter().map(|r| r.seasons).collect();
    len.sort_unstable();
    let q = |p: usize| {
        len.get((len.len().saturating_sub(1)) * p / 100)
            .copied()
            .unwrap_or(0)
    };
    let early = |max: u32| {
        rows.iter()
            .filter(|r| r.path == "Dominion" && r.seasons <= max)
            .count()
    };
    let _ = writeln!(
        o,
        "\nMatch length (seasons): 10th percentile {}, median {}, 90th percentile {}. Dominion wins by season 12: {:.1}% of matches; by season 20: {:.1}%.\n",
        q(10), q(50), q(90), pct(early(12), n), pct(early(20), n)
    );

    // Seats: appearances, wins, mean placing and score.
    let mut seats: BTreeMap<&str, (usize, usize, f64, f64)> = BTreeMap::new();
    for r in rows {
        for b in &r.blocs {
            let e = seats.entry(&b.seat).or_default();
            e.0 += 1;
            e.1 += (b.place == 1) as usize;
            e.2 += b.place as f64;
            e.3 += b.score;
        }
    }
    let blocs = rows.first().map_or(4, |r| r.blocs.len());
    let fair = 100.0 / blocs as f64;
    let _ = writeln!(o, "\n## Seats\n\nFair win rate with {blocs} blocs is {fair:.0}%.\n\n| Seat | Matches | Wins | Mean place | Mean score | Flag |\n|---|---|---|---|---|---|");
    for (s, (c, w, pl, sc)) in &seats {
        let rate = pct(*w, *c);
        let flag = if rate > fair * LOPSIDED {
            "too strong"
        } else if rate < fair / LOPSIDED {
            "too weak"
        } else {
            ""
        };
        let _ = writeln!(
            o,
            "| {s} | {c} | {rate:.1}% | {:.2} | {:.1} | {flag} |",
            pl / *c as f64,
            sc / *c as f64
        );
    }

    // Does the starting bloc decide the outcome?
    let _ = writeln!(o, "\n## Starting position\n\n| Starting output rank | Win rate | Mean place | Flag |\n|---|---|---|---|");
    for k in 1..=blocs as u8 {
        let all: Vec<_> = rows
            .iter()
            .flat_map(|r| &r.blocs)
            .filter(|b| b.start_rank == k)
            .collect();
        let w = all.iter().filter(|b| b.place == 1).count();
        let rate = pct(w, all.len());
        let mp = all.iter().map(|b| b.place as f64).sum::<f64>() / all.len().max(1) as f64;
        let flag = if rate > fair * LOPSIDED {
            "start decides"
        } else {
            ""
        };
        let _ = writeln!(o, "| {k} | {rate:.1}% | {mp:.2} | {flag} |");
    }

    // Does where a bloc starts decide it? Win rate by starting capital, best first (30+ starts).
    let mut caps: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for b in rows.iter().flat_map(|r| &r.blocs) {
        let e = caps.entry(&b.capital).or_default();
        e.0 += 1;
        e.1 += (b.place == 1) as usize;
    }
    let mut ranked: Vec<_> = caps
        .into_iter()
        .filter(|(_, (n, _))| *n >= 30)
        .map(|(c, (n, w))| (c, n, pct(w, n)))
        .collect();
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2));
    let _ = writeln!(
        o,
        "\n## Starting capital\n\n| Capital | Starts | Win rate | Flag |\n|---|---|---|---|"
    );
    for (c, n, r) in ranked.iter().take(12) {
        let flag = if *r > fair * LOPSIDED {
            "start decides"
        } else if *r < fair / LOPSIDED {
            "start loses"
        } else {
            ""
        };
        let _ = writeln!(o, "| {c} | {n} | {r:.1}% | {flag} |");
    }

    // Are scores comparable between maps?
    let _ = writeln!(o, "\n## Maps\n\n| Map | Matches | Mean score | Score spread | Mean length | Wars per match | Regions taken per match | Matches where nothing moves |\n|---|---|---|---|---|---|---|---|");
    for (i, name) in maps.iter().enumerate() {
        let rs: Vec<&Row> = rows.iter().filter(|r| r.map == i).collect();
        let sc: Vec<f64> = rs
            .iter()
            .flat_map(|r| r.blocs.iter().map(|b| b.score))
            .collect();
        let mean = sc.iter().sum::<f64>() / sc.len().max(1) as f64;
        let sd =
            (sc.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / sc.len().max(1) as f64).sqrt();
        let len = rs.iter().map(|r| r.seasons as f64).sum::<f64>() / rs.len().max(1) as f64;
        let wars = rs.iter().map(|r| r.wars as f64).sum::<f64>() / rs.len().max(1) as f64;
        let taken = rs.iter().map(|r| r.land.moved() as f64).sum::<f64>() / rs.len().max(1) as f64;
        let still = rs.iter().filter(|r| r.land.moved() == 0).count() as f64 * 100.0
            / rs.len().max(1) as f64;
        let _ = writeln!(
            o,
            "| {name} | {} | {mean:.1} | {sd:.1} | {len:.1} | {wars:.2} | {taken:.1} | {still:.0}% |",
            rs.len()
        );
    }
    let deals = rows.iter().map(|r| r.accepted as f64).sum::<f64>() / n.max(1) as f64;
    let _ = writeln!(o, "\nDeals accepted per match: {deals:.1}.");
    o
}
