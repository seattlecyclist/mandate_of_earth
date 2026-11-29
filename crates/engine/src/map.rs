//! The static, quantized map: loaded once from [`MapData`], then read-only.

use crate::fixed::Fx;
use crate::hash::StateHasher;
use mandate_types::{CutData, Error, HubKind, MapData, Result, TerritoryId, HAZARDS, SECTORS};
use std::collections::HashMap;

/// Most regions a map may have (indices are `u16`, and the spec targets 60 to 150).
pub const MAX_REGIONS: usize = 2_000;

/// One region's fixed data.
#[derive(Debug, Clone)]
pub struct RegionInfo {
    /// Stable id.
    pub id: TerritoryId,
    /// Display name.
    pub name: String,
    /// Starting residents.
    pub population: Fx,
    /// Starting output per season (annual / 4), millions.
    pub output: Fx,
    /// Largest city's population; picks capitals.
    pub largest_city: Fx,
    /// Sector shares.
    pub sectors: [Fx; SECTORS],
    /// `LQ^0.5` per sector (α = 0.5), precomputed.
    pub lq_sqrt: [Fx; SECTORS],
    /// Starting infrastructure, 0 to 5.
    pub infrastructure: Fx,
    /// Starting wellbeing, 0 to 100.
    pub wellbeing: Fx,
    /// Per-season hazard odds (annual / 4).
    pub hazard_p: [Fx; HAZARDS],
    /// Terrain defence multiplier.
    pub terrain: Fx,
    /// Real military base here.
    pub military_base: bool,
    /// Port here.
    pub port: bool,
    /// Parks and heritage sites.
    pub culture_sites: u32,
    /// Universities.
    pub universities: u32,
    /// Bitmask of [`HubKind`] that may be founded here.
    pub hub_sites: u8,
}

/// A static corridor.
#[derive(Debug, Clone, Copy)]
pub struct Corridor {
    /// One end.
    pub a: u16,
    /// Other end.
    pub b: u16,
    /// `d^1.5` with d in hundreds of km (at least 0.5), for the gravity model.
    pub dist_pow: Fx,
}

/// The loaded map.
#[derive(Debug, Clone)]
pub struct Map {
    /// Map id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Trend growth per season (g₀).
    pub trend: Fx,
    /// Regions.
    pub regions: Vec<RegionInfo>,
    /// Adjacency (borders plus corridors), sorted.
    pub adj: Vec<Vec<u16>>,
    /// Land borders only, sorted; a region with none (an island) falls back to its corridors.
    /// Used to cut the map into compact starting blocs.
    pub borders: Vec<Vec<u16>>,
    /// Corridors from freight data; empty maps fall back to borders.
    pub corridors: Vec<Corridor>,
    /// Vetted starting cuts: each is the owning bloc of every region.
    pub cuts: Vec<Vec<u8>>,
    /// Per-country multipliers on the victory bars: Dominion, Ascendancy, Renown,
    /// Prosperity (1 = the tuned default). See [`crate::Tuning::for_map`].
    pub balance: [Fx; 4],
    /// Hash of all of the above.
    pub hash: u64,
}

/// Bit for a hub kind.
pub fn hub_bit(k: HubKind) -> u8 {
    1 << (k as u8)
}

fn unit_clamp(x: f64, lo: f64, hi: f64) -> Fx {
    Fx::from_f64(if x.is_finite() { x.clamp(lo, hi) } else { lo })
}

/// A stored cut as owners per region. Every region must be in exactly one bloc, and
/// there must be 2 to 8 non-empty blocs.
fn load_cut(c: &CutData, index: &HashMap<&str, u16>) -> Result<Vec<u8>> {
    let bad = |why: &str| Err(Error::Invalid(format!("bad cut: {why}")));
    if !(2..=8).contains(&c.blocs.len()) {
        return bad("needs 2 to 8 blocs");
    }
    let mut owner = vec![u8::MAX; index.len()];
    for (b, ids) in c.blocs.iter().enumerate() {
        if ids.is_empty() {
            return bad("empty bloc");
        }
        for id in ids {
            let Some(&i) = index.get(id.0.as_str()) else {
                return bad(&format!("unknown region {}", id.0));
            };
            if owner[i as usize] != u8::MAX {
                return bad(&format!("region {} twice", id.0));
            }
            owner[i as usize] = b as u8;
        }
    }
    if owner.contains(&u8::MAX) {
        return bad("a region is in no bloc");
    }
    Ok(owner)
}

impl Map {
    /// Validate and quantize real data. Rejects maps the engine can't play.
    pub fn load(data: &MapData) -> Result<Map> {
        let n = data.regions.len();
        if !(4..=MAX_REGIONS).contains(&n) {
            return Err(Error::Invalid(format!(
                "map needs 4..={MAX_REGIONS} regions, has {n}"
            )));
        }
        let mut index: HashMap<&str, u16> = HashMap::with_capacity(n);
        for (i, r) in data.regions.iter().enumerate() {
            if index.insert(r.id.0.as_str(), i as u16).is_some() {
                return Err(Error::Invalid(format!("duplicate region id {}", r.id.0)));
            }
        }
        let mut regions = Vec::with_capacity(n);
        let mut adj: Vec<Vec<u16>> = vec![Vec::new(); n];
        for (i, r) in data.regions.iter().enumerate() {
            let pop = unit_clamp(r.population, 1.0, 2e9);
            let mut sectors = [Fx::ZERO; SECTORS];
            let total: f64 = r
                .sectors
                .iter()
                .filter(|x| x.is_finite() && **x > 0.0)
                .sum();
            for s in 0..SECTORS {
                let v = r.sectors[s];
                sectors[s] = if total > 0.0 && v.is_finite() && v > 0.0 {
                    Fx::from_f64(v / total)
                } else {
                    Fx::ratio(1, SECTORS as i64)
                };
            }
            regions.push(RegionInfo {
                id: r.id.clone(),
                name: r.name.clone(),
                population: pop,
                output: unit_clamp(r.output / 4.0, 0.001, 1e12),
                largest_city: if r.largest_city > 0.0 {
                    unit_clamp(r.largest_city, 0.0, 2e9)
                } else {
                    pop
                },
                sectors,
                lq_sqrt: r.lq.map(|q| unit_clamp(q, 0.2, 5.0).sqrt()),
                infrastructure: unit_clamp(r.infrastructure, 0.0, 5.0),
                wellbeing: unit_clamp(r.wellbeing, 0.0, 100.0),
                hazard_p: r.hazard_annual.map(|p| unit_clamp(p / 4.0, 0.0, 0.25)),
                terrain: unit_clamp(r.terrain, 1.0, 1.8),
                military_base: r.military_base,
                port: r.port,
                culture_sites: r.culture_sites.min(1_000),
                universities: r.universities.min(1_000),
                hub_sites: r.hub_sites.iter().fold(0, |m, k| m | hub_bit(*k)),
            });
            for nb in &r.neighbors {
                if let Some(&j) = index.get(nb.0.as_str()) {
                    if j as usize != i {
                        adj[i].push(j);
                        adj[j as usize].push(i as u16);
                    }
                }
            }
        }
        let mut borders = adj.clone();
        for b in &mut borders {
            b.sort_unstable();
            b.dedup();
        }
        let mut corridors = Vec::new();
        for l in &data.links {
            let (Some(&a), Some(&b)) = (index.get(l.a.0.as_str()), index.get(l.b.0.as_str()))
            else {
                continue;
            };
            if a == b {
                continue;
            }
            adj[a as usize].push(b);
            adj[b as usize].push(a);
            let d = unit_clamp(l.distance_km / 100.0, 0.5, 100.0);
            corridors.push(Corridor {
                a: a.min(b),
                b: a.max(b),
                dist_pow: d.pow_1_5(),
            });
        }
        corridors.sort_by_key(|c| (c.a, c.b));
        corridors.dedup_by_key(|c| (c.a, c.b));
        for a in &mut adj {
            a.sort_unstable();
            a.dedup();
        }
        for (b, a) in borders.iter_mut().zip(&adj) {
            if b.is_empty() {
                b.clone_from(a);
            }
        }
        let trend = unit_clamp(data.trend_growth_annual / 4.0, -0.05, 0.05);
        let mut map = Map {
            id: data.id.clone(),
            name: data.name.clone(),
            trend,
            regions,
            adj,
            borders,
            corridors,
            cuts: Vec::new(),
            balance: {
                let b = &data.balance;
                [b.dominion, b.ascendancy, b.renown, b.prosperity].map(|x| {
                    Fx::from_f64(if x.is_finite() {
                        x.clamp(0.25, 4.0)
                    } else {
                        1.0
                    })
                })
            },
            hash: 0,
        };
        for c in &data.cuts {
            map.cuts.push(load_cut(c, &index)?);
        }
        map.hash = map.compute_hash();
        Ok(map)
    }

    fn compute_hash(&self) -> u64 {
        let mut h = StateHasher::default();
        h.bytes(self.id.as_bytes());
        h.fx(self.trend);
        for r in &self.regions {
            h.bytes(r.id.0.as_bytes());
            for v in [
                r.population,
                r.output,
                r.largest_city,
                r.infrastructure,
                r.wellbeing,
                r.terrain,
            ] {
                h.fx(v);
            }
            h.fxs(&r.sectors);
            h.fxs(&r.lq_sqrt);
            h.fxs(&r.hazard_p);
            h.u64(((r.military_base as u64) << 1) | r.port as u64);
            h.u64(((r.culture_sites as u64) << 32) | r.universities as u64);
            h.u64(r.hub_sites as u64);
        }
        for a in &self.adj {
            h.u64(a.len() as u64);
            a.iter().for_each(|x| h.u64(*x as u64));
        }
        for b in &self.borders {
            h.u64(b.len() as u64);
            b.iter().for_each(|x| h.u64(*x as u64));
        }
        for c in &self.corridors {
            h.u64(((c.a as u64) << 16) | c.b as u64);
            h.fx(c.dist_pow);
        }
        for c in &self.cuts {
            h.bytes(c);
        }
        // Only a map tuned away from the defaults hashes its balance, so untuned
        // maps keep the hashes their recorded matches were played on.
        if self.balance != [Fx::ONE; 4] {
            self.balance.iter().for_each(|x| h.fx(*x));
        }
        h.finish()
    }

    /// Region index by id.
    pub fn find(&self, id: &str) -> Option<u16> {
        self.regions
            .iter()
            .position(|r| r.id.0 == id)
            .map(|i| i as u16)
    }

    /// Number of regions.
    pub fn len(&self) -> usize {
        self.regions.len()
    }

    /// Always false for a loaded map.
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }
}
