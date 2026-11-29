//! Edition folder -> [`GameMap`].

use crate::model::{GameMap, Licence, MapMeta};
use crate::raw::{City, Extras, Nation, Port, Source, StateRow, World};
use crate::readiness::grade;
use mandate_types::{Error, MapData, RegionData, Result, TerritoryId, HAZARDS, SECTORS};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Largest grid side and cell count accepted (earthciv grids have a few thousand to ~15k cells).
const MAX_DIM: usize = 4096;
const MAX_CELLS: usize = 1 << 20;

/// Loader options.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Accept a port with no declared licence (development only; never for published maps).
    pub allow_unlicensed: bool,
    /// Folder holding a supplementary `mandate.json` with columns the edition lacks (e.g. USGS quakes).
    pub supplement: Option<std::path::PathBuf>,
}

fn read<T: DeserializeOwned>(dir: &Path, name: &str) -> Result<T> {
    let bytes =
        std::fs::read(dir.join(name)).map_err(|e| Error::NotFound(format!("{name}: {e}")))?;
    serde_json::from_slice(&bytes).map_err(|e| Error::Invalid(format!("{name}: {e}")))
}

fn read_opt<T: DeserializeOwned + Default>(dir: &Path, name: &str) -> Result<T> {
    if dir.join(name).exists() {
        read(dir, name)
    } else {
        Ok(T::default())
    }
}

const FREE: [&str; 6] = ["MIT", "Apache-2.0", "ISC", "Unlicense", "CC0-1.0", "BSD"];

fn redistributable(l: &str) -> bool {
    FREE.iter().any(|f| l.starts_with(f)) || l.starts_with("CC-BY")
}

/// Islands (Sicily, Sardinia, Corsica) border nothing on the hex grid. Join each piece of the
/// map that no land border reaches to the nearest region across the water, by the closest
/// pair of coast hexes, until every region can reach every other. A connected map is unchanged.
fn sea_crossings(
    adj: &mut [BTreeSet<usize>],
    owner: &[i32],
    owner_of: &BTreeMap<usize, usize>,
    cols: usize,
    rows: usize,
) {
    let region = |c: usize| {
        usize::try_from(owner[c])
            .ok()
            .and_then(|o| owner_of.get(&o))
            .copied()
    };
    let coast: Vec<(usize, f64, f64)> = (0..owner.len())
        .filter_map(|c| {
            let r = region(c)?;
            let shore = neighbours(c % cols, c / cols, cols, rows).len() < 6
                || neighbours(c % cols, c / cols, cols, rows)
                    .iter()
                    .any(|&n| region(n).is_none());
            let (col, row) = ((c % cols) as f64, (c / cols) as f64);
            shore.then_some((r, col + 0.5 * (row % 2.0), row * 0.866_025_4))
        })
        .collect();
    loop {
        let mut comp = vec![usize::MAX; adj.len()];
        let mut sizes = Vec::new();
        for start in 0..adj.len() {
            if comp[start] != usize::MAX {
                continue;
            }
            let k = sizes.len();
            let (mut todo, mut n) = (vec![start], 0);
            comp[start] = k;
            while let Some(i) = todo.pop() {
                n += 1;
                for &j in &adj[i] {
                    if comp[j] == usize::MAX {
                        comp[j] = k;
                        todo.push(j);
                    }
                }
            }
            sizes.push(n);
        }
        if sizes.len() <= 1 {
            return;
        }
        // The smallest piece (first on ties) joins its nearest other piece.
        let small = (0..sizes.len()).min_by_key(|&k| (sizes[k], k)).unwrap_or(0);
        let mut best: Option<(f64, usize, usize)> = None;
        for &(a, ax, ay) in coast.iter().filter(|x| comp[x.0] == small) {
            for &(b, bx, by) in coast.iter().filter(|x| comp[x.0] != small) {
                let d = (ax - bx).hypot(ay - by);
                if best.is_none_or(|(bd, ..)| d < bd) {
                    best = Some((d, a, b));
                }
            }
        }
        let Some((_, a, b)) = best else { return };
        adj[a].insert(b);
        adj[b].insert(a);
    }
}

/// Odd-r pointy-top neighbours.
fn neighbours(col: usize, row: usize, cols: usize, rows: usize) -> Vec<usize> {
    let d: [(i64, i64); 6] = if row.is_multiple_of(2) {
        [(-1, -1), (0, -1), (-1, 0), (1, 0), (-1, 1), (0, 1)]
    } else {
        [(0, -1), (1, -1), (-1, 0), (1, 0), (0, 1), (1, 1)]
    };
    d.iter()
        .filter_map(|(dc, dr)| {
            let (c, r) = (col as i64 + dc, row as i64 + dr);
            (c >= 0 && r >= 0 && (c as usize) < cols && (r as usize) < rows)
                .then(|| r as usize * cols + c as usize)
        })
        .collect()
}

/// usaciv job groups -> engine sectors (index order farming, making, trade, know, energy, visitors).
/// Groups with no sector (admin, public_admin, other) are left out and shares renormalised.
const SECTOR_OF: [(&str, usize); 17] = [
    ("agriculture", 0),
    ("manufacturing", 1),
    ("construction", 1),
    ("wholesale", 2),
    ("retail", 2),
    ("transportation", 2),
    ("finance", 2),
    ("real_estate", 2),
    ("information", 3),
    ("professional", 3),
    ("management", 3),
    ("education", 3),
    ("health", 3),
    ("mining", 4),
    ("utilities", 4),
    ("arts", 5),
    ("accommodation", 5),
];

fn shares(jobs: &BTreeMap<String, Option<f64>>) -> Option<[f64; SECTORS]> {
    let mut v = [0.0; SECTORS];
    for (k, i) in SECTOR_OF {
        v[i] += jobs.get(k).copied().flatten().unwrap_or(0.0).max(0.0);
    }
    let t: f64 = v.iter().sum();
    (t > 0.0).then(|| v.map(|x| x / t))
}

const HAZARD_KEYS: [&str; HAZARDS] = ["storm", "flood", "quake", "fire", "drought"];

/// Load an edition folder (`world.json`, `states.json`, `nation.json`; optional `cities.json`,
/// `sources.json`, `mandate.json`) described by its `port` entry.
pub fn load_edition(dir: &Path, port: &Port, opts: &Options) -> Result<GameMap> {
    let licence = match &port.license {
        Some(l) if redistributable(l) => Licence {
            port: l.clone(),
            redistributable: true,
        },
        Some(l) => {
            return Err(Error::Forbidden(format!(
                "{}: licence {l} does not allow redistribution",
                port.repo
            )))
        }
        None if opts.allow_unlicensed => Licence {
            port: "unknown".into(),
            redistributable: false,
        },
        None => {
            return Err(Error::Forbidden(format!(
                "{}: no licence declared; ask the maker to add one before use",
                port.repo
            )))
        }
    };
    let world: World = read(dir, "world.json")?;
    let states: Vec<StateRow> = read(dir, "states.json")?;
    let nation: Nation = read(dir, "nation.json")?;
    let cities: Vec<City> = read_opt(dir, "cities.json")?;
    let sources: Vec<Source> = read_opt(dir, "sources.json")?;
    let (cols, rows) = (world.grid.cols, world.grid.rows);
    // Map files come from third parties: bound the grid before any allocation or loop depends on it.
    let cells = cols
        .checked_mul(rows)
        .filter(|_| (1..=MAX_DIM).contains(&cols) && (1..=MAX_DIM).contains(&rows))
        .filter(|c| *c <= MAX_CELLS)
        .ok_or_else(|| Error::Invalid(format!("world.json: grid {cols}x{rows} is out of range")))?;
    if world.owner.len() != cells {
        return Err(Error::Invalid(
            "world.json: owner length does not match grid".into(),
        ));
    }
    if !world.relief.is_empty() && world.relief.len() != cells {
        return Err(Error::Invalid(
            "world.json: relief length does not match grid".into(),
        ));
    }
    if world
        .owner
        .iter()
        .any(|o| usize::try_from(*o).is_ok_and(|o| o >= world.states.len()))
    {
        return Err(Error::Invalid(
            "world.json: owner refers to a missing state".into(),
        ));
    }
    // Precedence, lowest first: derived from edition files, the edition's mandate.json, the supplement.
    let cc_early = port
        .countries
        .first()
        .map(|c| c.to_lowercase())
        .unwrap_or_else(|| port.id.clone());
    let derived = crate::derive::derive(dir, &cc_early, &world, &states);
    let mut merged = derived.regions;
    let mut links = derived.links;
    let mut overlays = vec![read_opt::<Extras>(dir, "mandate.json")?];
    if let Some(s) = &opts.supplement {
        overlays.push(read_opt::<Extras>(s, "mandate.json")?);
    }
    for o in overlays {
        for (abbr, e) in o.regions {
            let base = merged.entry(abbr).or_default();
            *base = base.overlaid_with(e);
        }
        links.extend(o.links);
    }
    let extras = Extras {
        regions: merged,
        links,
    };

    let cc = port
        .countries
        .first()
        .map(|c| c.to_lowercase())
        .unwrap_or_else(|| port.id.clone());
    let per_capita = match (nation.nation.gdp, nation.nation.population) {
        (Some(g), Some(p)) if p > 0.0 => Some(g / p),
        _ => None,
    };
    let national_sectors = shares(&nation.nation.jobs);
    let mut warnings = Vec::new();
    let mut regions: Vec<RegionData> = Vec::new();
    let mut hexes: BTreeMap<TerritoryId, Vec<String>> = BTreeMap::new();
    let mut owner_of: BTreeMap<usize, usize> = BTreeMap::new(); // owner index -> position in `regions`
    for (idx, name) in world.states.iter().enumerate() {
        let Some(row) = states.iter().find(|s| s.abbr == name.abbr) else {
            warnings.push(format!("{}: no row in states.json, dropped", name.abbr));
            continue;
        };
        let cells: Vec<usize> = (0..world.owner.len())
            .filter(|c| world.owner[*c] == idx as i32)
            .collect();
        if cells.is_empty() {
            warnings.push(format!("{}: no hexes, dropped", row.abbr));
            continue;
        }
        let id = TerritoryId::new(format!("{cc}-{}", row.abbr.to_lowercase()));
        let pop = row
            .population
            .filter(|p| *p > 0.0)
            .ok_or_else(|| Error::Invalid(format!("{}: population missing", id.0)))?;
        let mut fb: Vec<String> = Vec::new();
        let output = match (row.gdp, per_capita) {
            (Some(g), _) => g / 1e6,
            (None, Some(pc)) => {
                fb.push("output".into());
                warnings.push(format!(
                    "{}: gdp missing, estimated from national per-capita",
                    id.0
                ));
                pc * pop / 1e6
            }
            (None, None) => {
                return Err(Error::Invalid(format!(
                    "{}: gdp missing and no national figure",
                    id.0
                )))
            }
        };
        let sectors = match (shares(&row.jobs), national_sectors) {
            (Some(s), _) => s,
            (None, Some(n)) => {
                fb.push("sectors".into());
                n
            }
            (None, None) => {
                return Err(Error::Invalid(format!(
                    "{}: no sector data, region or national",
                    id.0
                )))
            }
        };
        let lq = match national_sectors {
            Some(n) => std::array::from_fn(|i| {
                if n[i] > 0.0 {
                    (sectors[i] / n[i]).clamp(0.2, 5.0)
                } else {
                    1.0
                }
            }),
            None => [1.0; SECTORS],
        };
        let relief_mean = if world.relief.is_empty() {
            fb.push("terrain".into());
            0.0
        } else {
            cells
                .iter()
                .map(|c| f64::from(world.relief.get(*c).copied().unwrap_or(0)))
                .sum::<f64>()
                / cells.len() as f64
        };
        let mut ex = extras.regions.get(&row.abbr).cloned().unwrap_or_default();
        if derived.hazards_real && ex.hazards.is_none() {
            ex.hazards = Some(BTreeMap::new()); // the series lists no events for this region
        }
        if derived.hubs_real && ex.hub_sites.is_none() {
            ex.hub_sites = Some(Vec::new());
        }
        let mut hazard_annual = [0.0; HAZARDS];
        match &ex.hazards {
            Some(h) => {
                for (i, k) in HAZARD_KEYS.iter().enumerate() {
                    hazard_annual[i] = h.get(*k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                }
            }
            None => fb.push("hazards".into()),
        }
        let largest = cities
            .iter()
            .filter(|c| c.states.contains(&row.abbr))
            .filter_map(|c| c.population)
            .fold(0.0_f64, f64::max);
        if largest == 0.0 {
            fb.push("largest_city".into());
        }
        if ex.hub_sites.is_none() {
            fb.push("hub_sites".into());
        }
        if ex.wellbeing.is_none() {
            fb.push("wellbeing".into());
        }
        if ex.infrastructure.is_none() {
            fb.push("infrastructure".into());
        }
        let mut r = RegionData {
            id: id.clone(),
            name: row.name.clone(),
            population: pop,
            output,
            largest_city: if largest > 0.0 { largest } else { pop * 0.25 },
            sectors,
            lq,
            infrastructure: ex.infrastructure.unwrap_or(2.0).clamp(0.0, 5.0),
            wellbeing: ex.wellbeing.unwrap_or(50.0).clamp(0.0, 100.0),
            hazard_annual,
            terrain: 1.0 + 0.8 * relief_mean / 3.0,
            military_base: ex.military_base.unwrap_or(false),
            port: ex.port.unwrap_or(false),
            culture_sites: ex.culture_sites.unwrap_or(0),
            universities: ex.universities.unwrap_or(0),
            hub_sites: ex.hub_sites.unwrap_or_default(),
            neighbors: Vec::new(),
            fallbacks: fb,
        };
        r.fallbacks.sort();
        owner_of.insert(idx, regions.len());
        hexes.insert(
            id,
            cells
                .iter()
                .map(|c| format!("h:{}:{}", c % cols, c / cols))
                .collect(),
        );
        regions.push(r);
    }
    if regions.is_empty() {
        return Err(Error::Invalid("edition has no usable regions".into()));
    }
    // Land borders from hex adjacency.
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); regions.len()];
    for (c, o) in world.owner.iter().enumerate() {
        let Some(a) = owner_of.get(&usize::try_from(*o).unwrap_or(usize::MAX)) else {
            continue;
        };
        for n in neighbours(c % cols, c / cols, cols, rows) {
            if let Some(b) = usize::try_from(world.owner[n])
                .ok()
                .and_then(|o| owner_of.get(&o))
            {
                if a != b {
                    adj[*a].insert(*b);
                }
            }
        }
    }
    sea_crossings(&mut adj, &world.owner, &owner_of, cols, rows);
    let ids: Vec<TerritoryId> = regions.iter().map(|r| r.id.clone()).collect();
    for (i, r) in regions.iter_mut().enumerate() {
        r.neighbors = adj[i].iter().map(|j| ids[*j].clone()).collect();
        r.neighbors.sort();
    }
    // Stable order for byte-identical output.
    regions.sort_by(|a, b| a.id.cmp(&b.id));
    let known: BTreeSet<&TerritoryId> = ids.iter().collect();
    let links: Vec<_> = extras
        .links
        .into_iter()
        .filter(|l| known.contains(&l.a) && known.contains(&l.b))
        .collect();
    let (trend, trend_ok) = match (nation.nation.growth, nation.nation.growth_years) {
        (Some(g), Some([a, b])) if b > a => (g / f64::from(b - a), true),
        _ => (0.02, false),
    };
    if !trend_ok {
        warnings.push("national growth missing, using default trend 2%".into());
    }
    let map = MapData {
        id: cc,
        name: port.name.clone(),
        trend_growth_annual: trend,
        regions,
        links,
        cuts: vec![],
        balance: Default::default(),
    };
    let report = grade(&map);
    let mut attribution: Vec<String> = sources
        .iter()
        .map(|s| {
            format!(
                "{}, {} ({})",
                s.publisher,
                s.title,
                s.license.as_deref().unwrap_or("licence not stated")
            )
        })
        .collect();
    attribution.sort();
    attribution.dedup();
    Ok(GameMap {
        meta: MapMeta {
            source_port: format!("https://github.com/{}", port.repo),
            maker: port.author.clone().unwrap_or_else(|| "unknown".into()),
            hex_km: world.grid.radius.round() as u32,
            attribution,
            licence,
            readiness: report.level,
            notes: report.notes,
            warnings,
            hexes,
        },
        map,
    })
}
