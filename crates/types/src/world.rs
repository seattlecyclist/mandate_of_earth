//! The world across matches (rules: "Across matches"). A civilization holds a
//! country when it has the largest influence share there that week; dominance
//! sums each country's share weighted by the square root of its population.
//!
//! Every finished match counts, quick matches and private rooms alike. Only
//! players' civilizations hold countries and rank; the house personas are
//! ranked apart as benchmarks. Names that differ only in case, spacing or
//! look-alike characters are one civilization.

use std::collections::BTreeMap;

/// Countries' top shares shown per country.
pub const TOP_SHARES: usize = 4;
/// Civilizations shown in the dominance table.
pub const TOP_DOMINANCE: usize = 20;

/// One world era: an ISO week, Monday 00:00 UTC to the next Monday.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Era {
    /// ISO week, such as `2026-W48`.
    pub id: String,
    /// Start, unix seconds.
    pub starts_at: u64,
    /// End (the next era's start), unix seconds.
    pub ends_at: u64,
}

const WEEK: u64 = 7 * 86_400;

/// Days from 1970-01-01 to `y`-01-01.
fn days_to_year(y: i64) -> i64 {
    let p = y - 1;
    365 * (y - 1970) + (p / 4 - p / 100 + p / 400) - (1969 / 4 - 1969 / 100 + 1969 / 400)
}

/// Monday of ISO week 1 of `y`, in days since the epoch.
fn iso_year_start(y: i64) -> i64 {
    let jan4 = days_to_year(y) + 3;
    // 1970-01-01 was a Thursday: weekday 0 = Monday.
    let wd = (jan4 + 3).rem_euclid(7);
    jan4 - wd
}

impl Era {
    /// The era holding unix time `t`.
    pub fn at(t: u64) -> Era {
        let day = (t / 86_400) as i64;
        let monday = day - (day + 3).rem_euclid(7);
        let mut y = 1970 + monday.div_euclid(365);
        while iso_year_start(y) > monday {
            y -= 1;
        }
        while iso_year_start(y + 1) <= monday {
            y += 1;
        }
        let week = (monday - iso_year_start(y)) / 7 + 1;
        let starts_at = monday.max(0) as u64 * 86_400;
        Era {
            id: format!("{y}-W{week:02}"),
            starts_at,
            ends_at: starts_at + WEEK,
        }
    }
}

/// A civilization's influence share in a country, in thousandths.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Share {
    /// Civilization name.
    pub civ: String,
    /// Share, 0 to 1000.
    pub share_permille: u32,
}

/// One country on the world map.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorldCountry {
    /// Country id, as in `list_countries`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Real population.
    pub population: u64,
    /// Matches played there this era.
    pub matches: u32,
    /// The civilization with the largest share, or none (no shares, or a tie).
    pub holder: Option<String>,
    /// Top shares, largest first.
    pub shares: Vec<Share>,
}

/// How a civilization is drawn.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CivLook {
    /// `#rrggbb`.
    pub color: String,
    /// Emblem from `create_civilization`.
    pub emblem: String,
}

/// One row of the dominance table.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Dominance {
    /// Rank from 1.
    pub rank: u32,
    /// Civilization name.
    pub civ: String,
    /// Population-weighted share of Earth, 0 to 1000.
    pub score_permille: u32,
    /// Countries it holds.
    pub countries: u32,
}

/// The world map for one era.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct World {
    /// Current era.
    pub era: Era,
    /// The caller's civilization, if any.
    pub you: Option<String>,
    /// Every country.
    pub countries: Vec<WorldCountry>,
    /// Look of every civilization named above.
    pub civs: BTreeMap<String, CivLook>,
    /// Top players' civilizations by dominance. House agents never appear here.
    pub dominance: Vec<Dominance>,
    /// The house personas ranked the same way, apart from the players, as
    /// benchmarks. Their `countries` is the number they would hold.
    #[serde(default)]
    pub house: Vec<Dominance>,
}

/// Whether a civilization name is one of the house personas.
pub fn is_house(civ: &str) -> bool {
    let key = crate::name::name_key(civ);
    HOUSE_CIVS.iter().any(|h| crate::name::name_key(h) == key)
}

/// Merge shares whose names are the same civilization (same name key) and
/// name each after `prefer` when it has that key, else the spelling with the
/// most influence (ties: the first in byte order).
fn merge_by_key(shares: Vec<Share>, prefer: Option<&str>) -> Vec<Share> {
    use crate::name::name_key;
    let mut by: BTreeMap<String, (u32, BTreeMap<String, u32>)> = BTreeMap::new();
    for s in shares {
        let e = by.entry(name_key(&s.civ)).or_default();
        e.0 = e.0.saturating_add(s.share_permille);
        *e.1.entry(s.civ).or_default() += s.share_permille;
    }
    by.into_iter()
        .map(|(key, (sum, spellings))| {
            let civ = match prefer.filter(|p| name_key(p) == key) {
                Some(p) => p.to_string(),
                None => spellings
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
                    .map(|x| x.0)
                    .unwrap_or_default(),
            };
            Share {
                civ,
                share_permille: sum.min(1000),
            }
        })
        .collect()
}

/// Rank `(civ, weighted sum, countries held)` rows into a dominance table.
fn rank(score: BTreeMap<String, (f64, u32)>, total: f64) -> Vec<Dominance> {
    let mut rows: Vec<(String, u32, u32)> = score
        .into_iter()
        .map(|(civ, (s, n))| {
            let p = if total > 0.0 {
                (s / total).round() as u32
            } else {
                0
            };
            (civ, p, n)
        })
        .filter(|r| r.1 > 0 || r.2 > 0)
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
    rows.truncate(TOP_DOMINANCE);
    rows.into_iter()
        .enumerate()
        .map(|(i, (civ, score_permille, countries))| Dominance {
            rank: i as u32 + 1,
            civ,
            score_permille,
            countries,
        })
        .collect()
}

fn holder_of(shares: &[Share]) -> Option<String> {
    match shares {
        [a, b, ..] if a.share_permille == b.share_permille => None,
        [a, ..] if a.share_permille > 0 => Some(a.civ.clone()),
        _ => None,
    }
}

/// One country's inputs: every civilization's share this era.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountryShares {
    /// Country id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Real population.
    pub population: u64,
    /// Matches played there this era.
    pub matches: u32,
    /// Every civilization's share, any order.
    pub shares: Vec<Share>,
}

impl World {
    /// Apply the rules to every country's shares: holders, the top shares and
    /// the dominance table. `looks` gives each civilization's colour and emblem;
    /// civilizations without one are drawn with a neutral look.
    ///
    /// House personas are taken out of the shares, holders and dominance and
    /// ranked on their own in `house`. Shares naming one civilization in two
    /// spellings are merged first.
    pub fn from_shares(
        era: Era,
        you: Option<String>,
        countries: Vec<CountryShares>,
        looks: &BTreeMap<String, CivLook>,
    ) -> World {
        let weight = |c: &CountryShares| (c.population as f64).sqrt();
        let total: f64 = countries.iter().map(weight).sum();
        let mut score: BTreeMap<String, (f64, u32)> = BTreeMap::new();
        let mut house_score: BTreeMap<String, (f64, u32)> = BTreeMap::new();
        let mut out = Vec::with_capacity(countries.len());
        let by_size = |a: &Share, b: &Share| {
            b.share_permille
                .cmp(&a.share_permille)
                .then(a.civ.cmp(&b.civ))
        };
        for c in countries {
            let w = weight(&c);
            let (mut house, mut shares): (Vec<Share>, Vec<Share>) =
                merge_by_key(c.shares, you.as_deref())
                    .into_iter()
                    .partition(|s| is_house(&s.civ));
            shares.sort_by(by_size);
            house.sort_by(by_size);
            let holder = holder_of(&shares);
            for (list, board) in [(&shares, &mut score), (&house, &mut house_score)] {
                for s in list {
                    let e = board.entry(s.civ.clone()).or_default();
                    e.0 += w * f64::from(s.share_permille.min(1000));
                }
            }
            if let Some(h) = &holder {
                score.entry(h.clone()).or_default().1 += 1;
            }
            if let Some(h) = holder_of(&house) {
                house_score.entry(h).or_default().1 += 1;
            }
            shares.truncate(TOP_SHARES);
            out.push(WorldCountry {
                id: c.id,
                name: c.name,
                population: c.population,
                matches: c.matches,
                holder,
                shares,
            });
        }
        let dominance = rank(score, total);
        let house = rank(house_score, total);
        let mut civs = BTreeMap::new();
        let named = out
            .iter()
            .flat_map(|c| c.shares.iter().map(|s| &s.civ))
            .chain(dominance.iter().map(|d| &d.civ))
            .chain(house.iter().map(|d| &d.civ))
            .chain(you.iter());
        for n in named {
            let look = looks.get(n).cloned().unwrap_or_else(|| CivLook {
                color: "#8a8f87".into(),
                emblem: "star".into(),
            });
            civs.insert(n.clone(), look);
        }
        World {
            era,
            you,
            countries: out,
            civs,
            dominance,
            house,
        }
    }
}

/// The influence one ended match won, per civilization, written once per match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchInfluence {
    /// Match.
    pub match_id: crate::MatchId,
    /// Country id.
    pub country: String,
    /// Era id the match counts toward.
    pub era: String,
    /// Each seated civilization's share of the country's population it held at the end.
    pub influence: Vec<Share>,
}

/// One country's influence this era, summed over its matches.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CountryTally {
    /// Country id.
    pub country: String,
    /// Matches recorded.
    pub matches: u32,
    /// Each civilization's average influence over those matches, 0 to 1000.
    pub shares: Vec<Share>,
}

/// Civilization names the house uses; players can't claim them.
pub const HOUSE_CIVS: [&str; 5] = [
    "The Industrialist",
    "The Steward",
    "The Connector",
    "The Opportunist",
    "The Scholar",
];

/// Average per-match influence rows into country tallies: `(country, match, civ, permille)`.
/// Names with the same name key count as one civilization, shown in the
/// spelling that won the most influence.
pub fn tally<'a>(
    rows: impl IntoIterator<Item = (&'a str, &'a str, &'a str, u32)>,
) -> Vec<CountryTally> {
    type Civs<'a> = BTreeMap<String, (u64, BTreeMap<&'a str, u64>)>;
    let mut by: BTreeMap<&str, (std::collections::BTreeSet<&str>, Civs<'a>)> = BTreeMap::new();
    for (country, m, civ, p) in rows {
        let e = by.entry(country).or_default();
        e.0.insert(m);
        let c = e.1.entry(crate::name::name_key(civ)).or_default();
        c.0 += u64::from(p.min(1000));
        *c.1.entry(civ).or_default() += u64::from(p.min(1000));
    }
    by.into_iter()
        .map(|(country, (ms, civs))| {
            let n = ms.len() as u64;
            CountryTally {
                country: country.into(),
                matches: n as u32,
                shares: civs
                    .into_values()
                    .map(|(sum, spellings)| Share {
                        civ: spellings
                            .into_iter()
                            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
                            .map_or_else(String::new, |x| x.0.to_string()),
                        share_permille: ((sum + n / 2) / n.max(1)) as u32,
                    })
                    .collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eras_are_iso_weeks() {
        // 2026-11-29 is a Sunday in ISO week 48, which started Monday 2026-11-23.
        let e = Era::at(1_795_910_400 + 3600);
        assert_eq!(e.id, "2026-W48");
        assert_eq!(e.starts_at, 1_795_392_000);
        assert_eq!(e.ends_at - e.starts_at, WEEK);
        // 2027-01-01 is a Friday in 2026-W53; 2021-01-03 is in 2020-W53.
        assert_eq!(Era::at(1_798_761_600).id, "2026-W53");
        assert_eq!(Era::at(1_609_632_000).id, "2020-W53");
        assert_eq!(Era::at(1_000_000).id, "1970-W03");
    }

    fn share(civ: &str, p: u32) -> Share {
        Share {
            civ: civ.into(),
            share_permille: p,
        }
    }

    fn country(id: &str, population: u64, shares: Vec<Share>) -> CountryShares {
        CountryShares {
            id: id.into(),
            name: id.to_uppercase(),
            population,
            matches: 1,
            shares,
        }
    }

    #[test]
    fn holders_and_dominance_follow_the_rules() {
        let looks = BTreeMap::from([(
            "Iron Prairie".to_string(),
            CivLook {
                color: "#c0392b".into(),
                emblem: "star".into(),
            },
        )]);
        let w = World::from_shares(
            Era::at(1_795_910_400),
            Some("Iron Prairie".into()),
            vec![
                // sqrt weights 300 and 100: a quarter of Earth is the small one.
                country(
                    "us",
                    90_000,
                    vec![
                        share("Lagos Rising", 300),
                        share("Iron Prairie", 500),
                        share("a", 50),
                        share("b", 40),
                        share("c", 30),
                    ],
                ),
                country(
                    "br",
                    10_000,
                    vec![share("Lagos Rising", 400), share("Iron Prairie", 400)],
                ),
                country("ng", 0, vec![]),
            ],
            &looks,
        );
        assert_eq!(w.countries[0].holder.as_deref(), Some("Iron Prairie"));
        assert_eq!(w.countries[0].shares.len(), TOP_SHARES);
        assert_eq!(w.countries[0].shares[0], share("Iron Prairie", 500));
        assert_eq!(w.countries[1].holder, None, "a tie holds nothing");
        assert_eq!(w.countries[2].holder, None);
        // Iron Prairie: (300*500 + 100*400) / 400 = 475; Lagos: (300*300 + 100*400) / 400 = 325.
        assert_eq!(
            w.dominance[0],
            Dominance {
                rank: 1,
                civ: "Iron Prairie".into(),
                score_permille: 475,
                countries: 1
            }
        );
        assert_eq!(w.dominance[1].score_permille, 325);
        assert_eq!(w.civs["Iron Prairie"].color, "#c0392b");
        assert!(w.civs.contains_key("Lagos Rising") && w.civs.contains_key("a"));
    }

    #[test]
    fn tallies_average_each_civ_over_the_country_matches() {
        let t = tally([
            ("us", "m1", "A", 600),
            ("us", "m1", "B", 400),
            ("us", "m2", "A", 300),
            ("br", "m3", "B", 1000),
        ]);
        assert_eq!(t.len(), 2);
        let us = t.iter().find(|c| c.country == "us").unwrap();
        assert_eq!(us.matches, 2);
        assert_eq!(us.shares, vec![share("A", 450), share("B", 200)]);
    }

    #[test]
    fn house_personas_rank_apart_and_never_hold() {
        let w = World::from_shares(
            Era::at(1_795_910_400),
            None,
            vec![
                country(
                    "us",
                    10_000,
                    vec![share("The Industrialist", 700), share("Tidewater", 300)],
                ),
                country("br", 10_000, vec![share("the steward", 600)]),
            ],
            &BTreeMap::new(),
        );
        assert_eq!(w.countries[0].holder.as_deref(), Some("Tidewater"));
        assert_eq!(w.countries[0].shares, vec![share("Tidewater", 300)]);
        assert_eq!(w.countries[1].holder, None, "only house influence there");
        assert!(w.countries[1].shares.is_empty());
        let civs: Vec<&str> = w.dominance.iter().map(|d| d.civ.as_str()).collect();
        assert_eq!(civs, ["Tidewater"]);
        assert_eq!((w.dominance[0].rank, w.dominance[0].countries), (1, 1));
        let house: Vec<(&str, u32, u32)> = w
            .house
            .iter()
            .map(|d| (d.civ.as_str(), d.score_permille, d.countries))
            .collect();
        assert_eq!(
            house,
            [("The Industrialist", 350, 1), ("the steward", 300, 1)]
        );
        assert!(is_house("THE  SCHOLAR") && !is_house("Scholars of Ur"));
    }

    #[test]
    fn one_civilization_in_two_spellings_counts_once() {
        let t = tally([
            ("us", "m1", "Portericans", 400),
            ("us", "m2", "portericans", 200),
            ("us", "m2", "Tidewater", 500),
        ]);
        assert_eq!(t[0].shares.len(), 2);
        assert!(t[0].shares.contains(&share("Portericans", 300)));
        let w = World::from_shares(
            Era::at(1_795_910_400),
            Some("PorteRicans".into()),
            vec![country(
                "us",
                100,
                vec![share("portericans", 200), share("Portericans", 400)],
            )],
            &BTreeMap::new(),
        );
        assert_eq!(w.countries[0].shares, vec![share("PorteRicans", 600)]);
        assert_eq!(w.dominance.len(), 1);
        assert_eq!(
            w.dominance[0].civ, "PorteRicans",
            "shown as the caller's own name"
        );
    }
}
