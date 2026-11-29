//! The five victory paths (spec §2 "Five victory conditions"). Each can end a
//! match early at the end of a season; otherwise the highest score wins.

use crate::diplomacy::PactKind;
use crate::fixed::Fx;
use crate::map::{hub_bit, Map};
use crate::state::State;
use crate::tuning::Tuning;
use mandate_types::{HubKind, Sector};

/// The paths to victory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Path {
    /// Military: every rival's home capital, or a share of the regions it did not start with.
    Dominion = 0,
    /// Science: all five Frontier stages.
    Ascendancy = 1,
    /// Culture: Renown three times the next rival's.
    Renown = 2,
    /// Economy: grow its share of the map's output well past its start for three seasons running (three or more blocs).
    Prosperity = 3,
    /// Diplomacy: pacts with every surviving rival and the Assembly vote at season 30.
    Concord = 4,
    /// No early victory: highest score after the last season.
    Score = 5,
}

/// How a match ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Outcome {
    /// Winning bloc.
    pub winner: u8,
    /// How.
    pub path: Path,
    /// Season it ended.
    pub season: u32,
}

/// Concord counts a pact only if the pair held one for this many of the last [`CONCORD_WINDOW`] seasons,
/// so renewing everything just before the vote is not enough.
pub const CONCORD_HELD: u32 = 8;
/// Seasons looked back over for [`CONCORD_HELD`].
pub const CONCORD_WINDOW: u32 = 10;
/// Prosperity needs at least this many blocs: with two, half the output is the starting position.
pub const PROSPERITY_MIN_BLOCS: usize = 3;

/// Map size the Dominion share in [`Tuning::dominion_share`] is set for, in regions.
pub const DOMINION_REF_REGIONS: i64 = 27;

/// Share of rival land (by output) Dominion needs on this map: the tuned share on a
/// map of [`DOMINION_REF_REGIONS`] or fewer, scaled by `(ref / regions)^0.75` on
/// bigger maps, where each region is a smaller piece of the country.
pub fn dominion_need(t: &Tuning, s: &State) -> Fx {
    let n = (s.regions.len() as i64).max(DOMINION_REF_REGIONS);
    let x = Fx::int(DOMINION_REF_REGIONS) / Fx::int(n);
    let r = x.sqrt();
    t.dominion_share * r * r.sqrt()
}

/// Rival land a bloc holds, as a share of all the land it did not start with,
/// each region weighted by its starting output (taking a big city counts for more
/// than a county of farmland).
pub fn conquered_share(s: &State, b: usize) -> Fx {
    let (mut held, mut rest) = (Fx::ZERO, Fx::ZERO);
    for (r, w) in s.regions.iter().zip(&s.weight) {
        if r.home as usize != b && (r.home as usize) < s.blocs.len() {
            rest += *w;
            if r.owner as usize == b {
                held += *w;
            }
        }
    }
    held / rest.max(Fx(1))
}

/// Whether blocs `a` and `b` have held a pact long enough to count for Concord.
pub fn lasting_pact(s: &State, a: usize, b: usize) -> bool {
    let mask = (1u16 << CONCORD_WINDOW) - 1;
    (s.pact_seasons[a * s.blocs.len() + b] & mask).count_ones() >= CONCORD_HELD
}

/// End of season: note which pairs of blocs hold a pact (aid in transit doesn't count).
pub fn record_pacts(s: &mut State) {
    let n = s.blocs.len();
    for a in 0..n {
        for b in 0..n {
            let held = a != b
                && s.pacts.iter().any(|p| {
                    p.kind != PactKind::PendingAid
                        && ((p.a as usize, p.b as usize) == (a, b)
                            || (p.a as usize, p.b as usize) == (b, a))
                });
            let h = &mut s.pact_seasons[a * n + b];
            *h = *h << 1 | held as u16;
        }
    }
}

/// Research points needed for stage `n` (1-based) on this map.
pub fn stage_cost(s: &State, t: &Tuning, n: u8) -> Fx {
    s.research_unit * t.stage_cost * Fx::int(n as i64)
}

/// Research and Renown each bloc earns this season. Each is split into what the
/// bloc's land gives (its sector mix, universities and heritage sites) and what it
/// built (sector capital, campuses and parks); only the first is evened out.
struct Rates {
    research_land: Vec<Fx>,
    research_built: Vec<Fx>,
    renown_land: Vec<Fx>,
    renown_built: Vec<Fx>,
}

fn rates(map: &Map, t: &Tuning, s: &State) -> Rates {
    let n = s.blocs.len();
    let total_y: Fx = s.regions.iter().map(|r| r.output).sum();
    let mean_y = total_y / Fx::int(s.regions.len().max(1) as i64);
    let know = Sector::Know as usize;
    let vis = Sector::Visitors as usize;
    let mut x = Rates {
        research_land: vec![Fx::ZERO; n],
        research_built: vec![Fx::ZERO; n],
        renown_land: vec![Fx::ZERO; n],
        renown_built: vec![Fx::ZERO; n],
    };
    for (i, r) in s.regions.iter().enumerate() {
        let b = r.owner as usize;
        let info = &map.regions[i];
        let campus = r.hubs & hub_bit(HubKind::Campus) != 0;
        let park = r.hubs & hub_bit(HubKind::Park) != 0;
        x.research_land[b] += r.output * info.sectors[know] * info.lq_sqrt[know] * t.research_rate
            + mean_y * t.campus_research * Fx::int(info.universities.min(5) as i64);
        x.research_built[b] += r.capital[know] * t.research_capital
            + mean_y * t.campus_research * Fx::int(campus as i64);
        x.renown_land[b] += r.output * info.sectors[vis] * info.lq_sqrt[vis] * t.renown_visitors
            + mean_y * t.renown_site * Fx::int(info.culture_sites.min(10) as i64);
        x.renown_built[b] +=
            r.capital[vis] * t.renown_capital + mean_y * t.renown_site * Fx::int(4 * park as i64);
    }
    x
}

/// Most a bloc's research or Renown is scaled up or down to even out starting potential.
const SCALE_LIMIT: i64 = 4;

/// At the start: scale the research and Renown each bloc's land gives by the map mean
/// over its own, so every bloc can reach Ascendancy and Renown by what it builds, not
/// by where it starts. What a bloc builds counts the same for everyone.
pub fn init(map: &Map, t: &Tuning, s: &mut State) {
    let x = rates(map, t, s);
    let n = s.blocs.len().max(1) as i64;
    let scale = |own: Fx, all: &[Fx]| {
        let mean = all.iter().copied().sum::<Fx>() / Fx::int(n);
        (mean / own.max(Fx(1))).clamp(Fx::ONE / Fx::int(SCALE_LIMIT), Fx::int(SCALE_LIMIT))
    };
    for b in 0..s.blocs.len() {
        s.blocs[b].research_scale = scale(x.research_land[b], &x.research_land);
        s.blocs[b].renown_scale = scale(x.renown_land[b], &x.renown_land);
    }
}

/// End of season: accrue research and Renown, track prosperity streaks.
pub fn accrue(map: &Map, t: &Tuning, s: &mut State, migrants_before: &[Fx]) {
    let n = s.blocs.len();
    let total_y: Fx = s.regions.iter().map(|r| r.output).sum();
    let x = rates(map, t, s);
    for b in 0..n {
        if !s.blocs[b].alive {
            continue;
        }
        let moved_in = (s.blocs[b].migrants_in - migrants_before[b]).max(Fx::ZERO);
        let per_head = total_y
            / s.regions
                .iter()
                .map(|r| r.population)
                .sum::<Fx>()
                .max(Fx::ONE);
        let bloc = &mut s.blocs[b];
        bloc.renown += x.renown_land[b] * bloc.renown_scale
            + x.renown_built[b]
            + moved_in * per_head * t.renown_residents;
        bloc.research += x.research_land[b] * bloc.research_scale + x.research_built[b];
        while bloc.stages < 5 {
            let cost = s.research_unit * t.stage_cost * Fx::int(bloc.stages as i64 + 1);
            if bloc.research < cost {
                break;
            }
            bloc.research -= cost;
            bloc.stages += 1;
        }
    }
    record_pacts(s);
    earn_influence(s);
    // Prosperity is growing your own economy: only land held from the start counts, and
    // its people must be at least as well off as they started. Conquest is Dominion's path.
    for b in 0..n {
        let (share, content) = prosperity_now(s, b);
        let bloc = &mut s.blocs[b];
        bloc.prosperity_streak = if content && share >= bloc.output_share0 + t.prosperity_gain {
            bloc.prosperity_streak.saturating_add(1)
        } else {
            0
        };
    }
}

/// A bloc's home land's share of the map's output now, and whether its people are at
/// least as well off as at the start (the two Prosperity tests).
pub fn prosperity_now(s: &State, b: usize) -> (Fx, bool) {
    let total: Fx = s.regions.iter().map(|r| r.output).sum();
    let share = s.home_output(b) / total.max(Fx(1));
    (
        share,
        crate::score::weighted_wellbeing(s, b) >= s.blocs[b].wellbeing0,
    )
}

/// Influence a bloc earns each season: one per rival it holds a pact with, plus
/// its trust over 50 (0 to 2). Banked for lobbying the Assembly.
pub fn earn_influence(s: &mut State) {
    let n = s.blocs.len();
    for b in 0..n {
        if !s.blocs[b].alive {
            continue;
        }
        let pacts = (0..n)
            .filter(|&o| o != b && s.pact_seasons[b * n + o] & 1 != 0)
            .count() as i64;
        let trust = Fx::int(crate::diplomacy::trust(s, b) as i64) / Fx::int(50);
        s.blocs[b].influence += Fx::int(pacts) + trust;
    }
}

/// Whether bloc `c` stands for the Assembly: it has held a lasting pact
/// ([`lasting_pact`]) with at least half of its surviving rivals.
pub fn stands(s: &State, c: usize) -> bool {
    let n = s.blocs.len();
    if !s.blocs[c].alive {
        return false;
    }
    let rivals: Vec<usize> = (0..n).filter(|&o| o != c && s.blocs[o].alive).collect();
    let pacts = rivals.iter().filter(|&&o| lasting_pact(s, c, o)).count();
    !rivals.is_empty() && pacts * 2 >= rivals.len()
}

/// How the Assembly would vote now: each living bloc casts its population. A
/// candidate ([`stands`]) votes for itself; any other bloc votes for the candidate
/// it is not at war with that has its most support, where support is goodwill
/// (2 per pact held with it, plus its kept pacts, minus 3 per broken one) plus the
/// influence that candidate spent lobbying it; no support, no vote.
/// Returns votes per bloc and the total population.
pub fn assembly_tally(s: &State) -> (Vec<Fx>, Fx) {
    let n = s.blocs.len();
    let alive: Vec<usize> = (0..n).filter(|&b| s.blocs[b].alive).collect();
    let candidates: Vec<usize> = alive.iter().copied().filter(|&c| stands(s, c)).collect();
    let support = |voter: usize, c: usize| -> Fx {
        let pacts = s
            .pacts
            .iter()
            .filter(|p| {
                (p.a as usize == voter && p.b as usize == c)
                    || (p.b as usize == voter && p.a as usize == c)
            })
            .count() as i64;
        let r = s.blocs[c].record;
        Fx::int(2 * pacts + r.kept as i64 - 3 * r.broken as i64) + s.sway[voter * n + c]
    };
    let mut votes = vec![Fx::ZERO; n];
    let mut total = Fx::ZERO;
    for &v in &alive {
        let w = s.bloc_population(v);
        total += w;
        let choice = if candidates.contains(&v) {
            Some(v)
        } else {
            candidates
                .iter()
                .copied()
                .filter(|&c| !s.at_war(v, c) && support(v, c).is_pos())
                .max_by_key(|&c| (support(v, c), std::cmp::Reverse(c)))
        };
        if let Some(c) = choice {
            votes[c] += w;
        }
    }
    (votes, total)
}

/// Share of the map's population the Assembly winner must carry.
pub fn assembly_majority() -> Fx {
    Fx::ratio(60, 100)
}

/// The Assembly vote: the candidate carrying [`assembly_majority`] of population, if any.
pub fn assembly(s: &State) -> Option<usize> {
    let (votes, total) = assembly_tally(s);
    let need = total * assembly_majority();
    (0..s.blocs.len()).find(|&c| stands(s, c) && votes[c] > need)
}

/// Check every path, in a fixed order, for a winner at the end of this season.
pub fn check(t: &Tuning, s: &State) -> Option<Outcome> {
    let n = s.blocs.len();
    let season = s.season;
    let won = |b: usize, path| {
        Some(Outcome {
            winner: b as u8,
            path,
            season,
        })
    };
    let need = dominion_need(t, s);
    for b in (0..n).filter(|&b| season >= t.dominion_from && s.blocs[b].alive) {
        let all_capitals = (0..n)
            .filter(|&o| o != b)
            .all(|o| s.regions[s.blocs[o].home_capital as usize].owner as usize == b);
        if all_capitals || conquered_share(s, b) >= need {
            return won(b, Path::Dominion);
        }
    }
    for b in (0..n).filter(|&b| s.blocs[b].alive) {
        if s.blocs[b].stages >= 5 {
            return won(b, Path::Ascendancy);
        }
    }
    if season >= t.renown_from {
        for b in (0..n).filter(|&b| s.blocs[b].alive) {
            let mine = s.blocs[b].renown;
            let next = (0..n)
                .filter(|&o| o != b && s.blocs[o].alive)
                .map(|o| s.blocs[o].renown)
                .max()
                .unwrap_or_default();
            if mine.is_pos() && mine >= t.renown_ratio * next {
                return won(b, Path::Renown);
            }
        }
    }
    let prosper = n >= PROSPERITY_MIN_BLOCS && season >= t.prosperity_from;
    for b in (0..n).filter(|&b| prosper && s.blocs[b].alive) {
        if s.blocs[b].prosperity_streak >= t.prosperity_seasons {
            return won(b, Path::Prosperity);
        }
    }
    if season == t.assembly_season {
        if let Some(b) = assembly(s) {
            return won(b, Path::Concord);
        }
    }
    None
}

/// Progress toward each path for a bloc, 0 to 1, in [`Path`] order (Score excluded). For digests and the UI.
pub fn progress(t: &Tuning, s: &State, b: usize) -> [Fx; 5] {
    let n = s.blocs.len();
    let caps = (0..n)
        .filter(|&o| o != b && s.regions[s.blocs[o].home_capital as usize].owner as usize == b)
        .count() as i64;
    let dominion = (conquered_share(s, b) / dominion_need(t, s).max(Fx(1)))
        .max(Fx::int(caps) / Fx::int((n as i64 - 1).max(1)));
    let next_cost = s.research_unit * t.stage_cost * Fx::int(s.blocs[b].stages as i64 + 1);
    let ascend = (Fx::int(s.blocs[b].stages as i64)
        + (s.blocs[b].research / next_cost.max(Fx(1))).min(Fx::ONE))
        / Fx::int(5);
    let next = (0..n)
        .filter(|&o| o != b && s.blocs[o].alive)
        .map(|o| s.blocs[o].renown)
        .max()
        .unwrap_or_default();
    let renown = s.blocs[b].renown / (t.renown_ratio * next).max(Fx(1));
    // Seasons of the streak so far, plus how far this season's growth is toward the bar
    // when it is not there yet (so progress shows before the streak starts).
    let (share, content) = prosperity_now(s, b);
    let gain = share - s.blocs[b].output_share0;
    let partial = if content && gain < t.prosperity_gain {
        (gain / t.prosperity_gain.max(Fx(1))).clamp(Fx::ZERO, Fx::ONE)
    } else {
        Fx::ZERO
    };
    let prosper = (Fx::int(s.blocs[b].prosperity_streak as i64) + partial)
        / Fx::int(t.prosperity_seasons as i64);
    let alive_rivals = (0..n).filter(|&o| o != b && s.blocs[o].alive).count() as i64;
    let pacted = (0..n)
        .filter(|&o| o != b && s.blocs[o].alive && lasting_pact(s, b, o))
        .count() as i64;
    // Concord: a candidate's share of a majority if the vote were held now; before it
    // stands, half of the way there is its lasting pacts toward half of its rivals.
    let concord = if stands(s, b) {
        let (votes, total) = assembly_tally(s);
        let need = total * assembly_majority();
        if votes[b] > need {
            Fx::ONE
        } else {
            (votes[b] / need.max(Fx(1))).min(Fx::ratio(99, 100))
        }
    } else {
        let half = (alive_rivals + 1) / 2;
        Fx::ratio(1, 2) * (Fx::int(pacted) / Fx::int(half.max(1))).min(Fx::ONE)
    };
    [dominion, ascend, renown, prosper, concord].map(|x| x.clamp(Fx::ZERO, Fx::ONE))
}

/// What stands between a bloc and one victory path, in engine numbers, for agents
/// and the UI (`have` against `need`, the season the path opens, and rivals that
/// are still missing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    /// The path.
    pub path: Path,
    /// Progress, 0 to 1, as in [`progress`].
    pub progress: Fx,
    /// First season the path can be won (0 if it can be won any season).
    pub opens: u32,
    /// The bloc's current measure: Dominion rival land share; Ascendancy stages plus
    /// research toward the next; Renown multiple of the next rival; Prosperity home
    /// output share; Concord rivals with a lasting pact.
    pub have: Fx,
    /// What winning needs, in the same unit.
    pub need: Fx,
    /// Dominion: rival capitals not held. Concord: rivals without a lasting pact.
    /// Renown: the next rival.
    pub missing: Vec<u8>,
    /// Prosperity: people at least as well off as at the start.
    pub content: bool,
    /// Prosperity: seasons of the streak so far, and seasons needed.
    pub streak: (u8, u8),
    /// Concord: stands for the Assembly, and its banked influence.
    pub stands: bool,
    /// Concord: influence banked for lobbying.
    pub influence: Fx,
    /// Concord: lasting pacts held, out of surviving rivals.
    pub pacts: (u8, u8),
}

/// [`Diagnosis`] for every path of a bloc, in [`Path`] order (Score excluded).
pub fn diagnose(t: &Tuning, s: &State, b: usize) -> [Diagnosis; 5] {
    let n = s.blocs.len();
    let prog = progress(t, s, b);
    let rivals: Vec<usize> = (0..n).filter(|&o| o != b && s.blocs[o].alive).collect();
    let base = |path: Path, i: usize, opens: u32, have: Fx, need: Fx| Diagnosis {
        path,
        progress: prog[i],
        opens,
        have,
        need,
        missing: Vec::new(),
        content: true,
        streak: (0, 0),
        stands: false,
        influence: Fx::ZERO,
        pacts: (0, 0),
    };
    let mut dom = base(
        Path::Dominion,
        0,
        t.dominion_from,
        conquered_share(s, b),
        dominion_need(t, s),
    );
    dom.missing = (0..n)
        .filter(|&o| o != b && s.regions[s.blocs[o].home_capital as usize].owner as usize != b)
        .map(|o| o as u8)
        .collect();
    let bl = &s.blocs[b];
    let next_cost = s.research_unit * t.stage_cost * Fx::int(bl.stages as i64 + 1);
    let asc = base(
        Path::Ascendancy,
        1,
        0,
        Fx::int(bl.stages as i64) + (bl.research / next_cost.max(Fx(1))).min(Fx::ONE),
        Fx::int(5),
    );
    let next = rivals
        .iter()
        .copied()
        .max_by_key(|&o| (s.blocs[o].renown, std::cmp::Reverse(o)));
    let next_renown = next.map_or(Fx::ZERO, |o| s.blocs[o].renown);
    let mut ren = base(
        Path::Renown,
        2,
        t.renown_from,
        bl.renown / next_renown.max(Fx(1)),
        t.renown_ratio,
    );
    ren.missing = next.map(|o| o as u8).into_iter().collect();
    let (share, content) = prosperity_now(s, b);
    let mut pro = base(
        Path::Prosperity,
        3,
        t.prosperity_from,
        share,
        bl.output_share0 + t.prosperity_gain,
    );
    pro.content = content;
    pro.streak = (bl.prosperity_streak, t.prosperity_seasons);
    let lacking: Vec<u8> = rivals
        .iter()
        .copied()
        .filter(|&o| !lasting_pact(s, b, o))
        .map(|o| o as u8)
        .collect();
    let (votes, total) = assembly_tally(s);
    let mut con = base(
        Path::Concord,
        4,
        t.assembly_season,
        votes[b] / total.max(Fx(1)),
        assembly_majority(),
    );
    con.stands = stands(s, b);
    con.influence = bl.influence;
    con.pacts = ((rivals.len() - lacking.len()) as u8, rivals.len() as u8);
    con.missing = lacking;
    [dom, asc, ren, pro, con]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocs::partition;
    use crate::diplomacy::Pact;
    use crate::testmap;

    fn state() -> (Map, State, Tuning) {
        let map = Map::load(&testmap::grid(8, 6, 3)).unwrap();
        let owners = partition(&map, 5, 4);
        let s = State::new(&map, &owners, 4);
        (map, s, Tuning::default())
    }

    #[test]
    fn diagnosis_names_what_is_missing() {
        let (_, mut s, t) = state();
        s.season = 3;
        let d = diagnose(&t, &s, 0);
        assert_eq!(d[0].path, Path::Dominion);
        assert_eq!(d[0].missing, vec![1, 2, 3], "no rival capital held");
        assert_eq!(d[0].opens, t.dominion_from);
        assert_eq!(d[4].missing, vec![1, 2, 3], "no lasting pacts");
        assert_eq!(d[3].streak, (0, t.prosperity_seasons));
        assert!(d[3].content);
        // Prosperity progress shows growth before the streak starts.
        s.blocs[0].output_share0 = prosperity_now(&s, 0).0;
        assert_eq!(progress(&t, &s, 0)[3], Fx::ZERO);
        let home: Vec<usize> = (0..s.regions.len())
            .filter(|&i| s.regions[i].home == 0)
            .collect();
        for &i in &home {
            s.regions[i].output = Fx::ratio(105, 100) * s.regions[i].output;
        }
        assert!(progress(&t, &s, 0)[3] > Fx::ZERO);
    }

    #[test]
    fn nobody_wins_at_the_start() {
        let (_, s, t) = state();
        assert_eq!(check(&t, &s), None);
    }

    #[test]
    fn dominion_by_capitals_or_by_share() {
        let (_, mut s, t) = state();
        s.season = t.dominion_from;
        for o in 1..4 {
            let c = s.blocs[o].home_capital as usize;
            s.regions[c].owner = 0;
        }
        assert_eq!(
            check(&t, &s).map(|o| (o.winner, o.path)),
            Some((0, Path::Dominion))
        );
        s.season = t.dominion_from - 1;
        assert_eq!(check(&t, &s), None, "no Dominion before dominion_from");
        let (_, mut s, t) = state();
        s.season = t.dominion_from;
        let n = s.regions.len();
        let caps: Vec<usize> = s.blocs.iter().map(|b| b.home_capital as usize).collect();
        // Take rivals' regions (never a capital), largest first, until the share is reached.
        let mut rivals: Vec<usize> = (0..n)
            .filter(|&i| !caps.contains(&i) && s.regions[i].owner != 2)
            .collect();
        rivals.sort_by_key(|&i| (std::cmp::Reverse(s.weight[i]), i));
        let need = dominion_need(&t, &s);
        assert!(
            need < t.dominion_share,
            "a 48-region map needs less than the reference share"
        );
        let mut taken = 0;
        while conquered_share(&s, 2) < need {
            assert_eq!(check(&t, &s), None, "short of the share");
            s.regions[rivals[taken]].owner = 2;
            taken += 1;
        }
        assert!(taken > 1);
        assert_eq!(
            check(&t, &s).map(|o| (o.winner, o.path)),
            Some((2, Path::Dominion))
        );
    }

    #[test]
    fn ascendancy_renown_and_prosperity() {
        let (_, mut s, t) = state();
        s.blocs[1].stages = 5;
        assert_eq!(check(&t, &s).map(|o| o.path), Some(Path::Ascendancy));
        let (_, mut s, t) = state();
        s.season = t.renown_from + 2;
        for b in 0..4 {
            s.blocs[b].renown = Fx::int(10);
        }
        s.blocs[3].renown = Fx::int(50);
        assert_eq!(
            check(&t, &s).map(|o| (o.winner, o.path)),
            Some((3, Path::Renown))
        );
        s.season = t.renown_from - 5;
        assert_eq!(check(&t, &s), None, "renown can't win before renown_from");
        let (_, mut s, t) = state();
        s.blocs[0].prosperity_streak = t.prosperity_seasons;
        s.season = t.prosperity_from - 1;
        assert_eq!(check(&t, &s), None, "no Prosperity before prosperity_from");
        s.season = t.prosperity_from;
        assert_eq!(check(&t, &s).map(|o| o.path), Some(Path::Prosperity));
    }

    #[test]
    fn prosperity_counts_own_land_and_content_people() {
        let (map, mut s, t) = state();
        let none = vec![Fx::ZERO; 4];
        // Conquest alone: taking every rival region adds no home output.
        for r in s.regions.iter_mut().filter(|r| r.owner != 0) {
            r.owner = 0;
        }
        accrue(&map, &t, &mut s, &none);
        assert_eq!(
            s.blocs[0].prosperity_streak, 0,
            "captured output doesn't count"
        );
        // Growing its own land does count, while its people are as well off as at the start.
        let (map, mut s, t) = state();
        for r in s.regions.iter_mut().filter(|r| r.owner == 0) {
            r.output = Fx::int(3) * r.output;
        }
        accrue(&map, &t, &mut s, &none);
        assert_eq!(s.blocs[0].prosperity_streak, 1);
        for r in s.regions.iter_mut().filter(|r| r.owner == 0) {
            r.wellbeing -= Fx::int(5);
        }
        accrue(&map, &t, &mut s, &none);
        assert_eq!(
            s.blocs[0].prosperity_streak, 0,
            "not while its people are worse off"
        );
    }

    #[test]
    fn nobody_wins_by_the_starting_layout() {
        // Two blocs each hold about half the map from the start: that is neither
        // Dominion (nothing taken) nor Prosperity (needs three blocs).
        let map = Map::load(&testmap::grid(8, 6, 3)).unwrap();
        let owners = partition(&map, 5, 2);
        let mut s = State::new(&map, &owners, 2);
        let t = Tuning::default();
        s.blocs[0].prosperity_streak = t.prosperity_seasons;
        s.blocs[1].prosperity_streak = t.prosperity_seasons;
        assert_eq!(check(&t, &s), None);
    }

    #[test]
    fn concord_is_an_assembly_vote_that_lobbying_can_swing() {
        let (_, mut s, t) = state();
        s.season = t.assembly_season;
        let pact = |id, a, b| Pact {
            id,
            kind: PactKind::Truce,
            a,
            b,
            until: 99,
            share: Fx::ZERO,
        };
        s.pacts = vec![pact(1, 0, 1)];
        for _ in 0..CONCORD_WINDOW {
            record_pacts(&mut s);
        }
        assert!(
            !stands(&s, 0),
            "a lasting pact with 1 of 3 rivals is not enough to stand"
        );
        assert_eq!(check(&t, &s), None);
        let before = progress(&t, &s, 0)[4];
        assert!(before > Fx::ZERO, "progress shows the pacts it has");
        // A pact signed just before the vote is not lasting yet.
        s.pacts.push(pact(2, 0, 2));
        record_pacts(&mut s);
        assert!(!stands(&s, 0));
        for _ in 1..CONCORD_HELD {
            record_pacts(&mut s);
        }
        // Lasting pacts with half its rivals: bloc 0 stands, and blocs 1 and 2, which hold
        // pacts with it, vote for it.
        assert!(stands(&s, 0) && !stands(&s, 1));
        assert_eq!(
            check(&t, &s).map(|o| (o.winner, o.path)),
            Some((0, Path::Concord))
        );
        // If both pacts lapse on the eve of the vote, bloc 0 still stands but has no
        // support: no snap to zero, but no majority either, until it lobbies.
        s.pacts.clear();
        assert_eq!(check(&t, &s), None);
        assert!(progress(&t, &s, 0)[4] > Fx::ZERO);
        let n = s.blocs.len();
        s.sway[n] = Fx::int(3);
        s.sway[2 * n] = Fx::int(3);
        assert_eq!(
            check(&t, &s).map(|o| o.winner),
            Some(0),
            "lobbying wins the votes back"
        );
        s.season = t.assembly_season + 1;
        assert_eq!(check(&t, &s), None, "the vote is only held once");
    }

    #[test]
    fn influence_comes_from_pacts_and_trust() {
        let (_, mut s, _) = state();
        let n = s.blocs.len();
        s.pact_seasons[1] = 1;
        s.pact_seasons[2] = 1;
        earn_influence(&mut s);
        // Two pacts plus trust 50 / 50.
        assert_eq!(s.blocs[0].influence, Fx::int(3));
        assert_eq!(s.blocs[3].influence, Fx::ONE);
        let _ = n;
    }
}
