//! Real-data extras derived from the optional files an earthciv edition ships beside `world.json`:
//! `disasters` (NOAA billion-dollar events), `infrastructure` (ports), `resources` (power plants),
//! `wonders` (parks, landmarks, universities) and `military` (installations).
//! An explicit `mandate.json` entry always wins over what is derived here.

use crate::raw::{ExtraRegion, StateRow, World};
use mandate_types::{HubKind, LinkData, TerritoryId};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

fn load<T: DeserializeOwned>(dir: &Path, name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(dir.join(name)).ok()?).ok()
}

#[derive(Deserialize)]
struct Disasters {
    noaa: Option<Noaa>,
}
#[derive(Deserialize)]
struct Noaa {
    years: [u32; 2],
    states: BTreeMap<String, NoaaState>,
}
#[derive(Deserialize)]
struct NoaaState {
    #[serde(default)]
    count: BTreeMap<String, f64>,
}
/// Brazil's civil-defence series: mean records per municipality per five-year period, by state.
#[derive(Deserialize)]
struct Series {
    states: BTreeMap<String, BTreeMap<String, Vec<f64>>>,
}
#[derive(Deserialize)]
struct Infra {
    #[serde(default)]
    ports: Vec<Located>,
    /// `[cell_a, cell_b, class, ..]`: class 0 is the principal road class.
    #[serde(default)]
    roads: Vec<Vec<serde_json::Value>>,
    /// `[cell_a, cell_b, tier]`: tier 0 is the main line.
    #[serde(default)]
    rail: Vec<Vec<serde_json::Value>>,
}
#[derive(Deserialize)]
struct Trade {
    #[serde(default)]
    zones: Vec<Zone>,
    #[serde(default)]
    routes: Vec<Route>,
}
#[derive(Deserialize)]
struct Zone {
    id: String,
    #[serde(default)]
    states: Vec<String>,
}
#[derive(Deserialize)]
struct Route {
    a: String,
    b: String,
    value_musd: f64,
    dist_km: f64,
}
#[derive(Deserialize)]
struct Located {
    state: Option<String>,
    kind: Option<String>,
    rule: Option<String>,
    status: Option<String>,
}
#[derive(Deserialize)]
struct Resources {
    #[serde(default)]
    items: Vec<Located2>,
    #[serde(default)]
    types: Vec<ResType>,
}
#[derive(Deserialize)]
struct Located2 {
    #[serde(rename = "type")]
    ty: String,
    state: Option<String>,
}
#[derive(Deserialize)]
struct ResType {
    id: String,
    category: Option<String>,
}
#[derive(Deserialize)]
struct Wonders {
    #[serde(default)]
    wonders: Vec<Located>,
}
#[derive(Deserialize)]
struct Military {
    #[serde(default)]
    installations: Vec<Located>,
}

/// Annual probability from an observed yearly rate: `r / (1 + r)`, bounded below 1 and exact in f64.
fn annual(events: f64, years: f64) -> f64 {
    let r = events / years;
    ((r / (1.0 + r)) * 1000.0).round() / 1000.0
}

/// Result of [`derive`].
pub struct Derived {
    /// Extras per state abbreviation.
    pub regions: BTreeMap<String, ExtraRegion>,
    /// A hazard series was present: regions it does not list had no events.
    pub hazards_real: bool,
    /// A hub source was present: regions it does not list have no hubs.
    pub hubs_real: bool,
    /// Freight corridors between regions, from the top interstate flows.
    pub links: Vec<LinkData>,
}

/// Derive per-region extras keyed by state abbreviation.
pub fn derive(dir: &Path, cc: &str, world: &World, states: &[StateRow]) -> Derived {
    let mut out: BTreeMap<String, ExtraRegion> = BTreeMap::new();
    let mut hazards_real = false;
    if let Some(Disasters { noaa: Some(n) }) = load(dir, "disasters.json") {
        hazards_real = true;
        let years = f64::from(n.years[1] - n.years[0] + 1);
        for (abbr, s) in &n.states {
            let c = |k: &str| s.count.get(k).copied().unwrap_or(0.0);
            // storm, flood, quake, fire, drought; NOAA has no earthquake series, so quake stays 0.
            let h = [
                ("storm", c("severe_storm") + c("tropical_cyclone")),
                ("flood", c("flooding")),
                ("fire", c("wildfire")),
                ("drought", c("drought")),
            ];
            let e = out.entry(abbr.clone()).or_default();
            let mut m: BTreeMap<String, f64> = h
                .iter()
                .map(|(k, v)| ((*k).to_string(), annual(*v, years)))
                .collect();
            m.insert("quake".into(), 0.0);
            e.hazards = Some(m);
        }
    }
    if !hazards_real {
        if let Some(Series { states }) = load::<Series>(dir, "series_disasters.json") {
            hazards_real = true;
            // Latest three periods, records per municipality per year; floods include landslides.
            let rate = |m: &BTreeMap<String, Vec<f64>>, ks: &[&str]| -> f64 {
                ks.iter()
                    .filter_map(|k| m.get(*k))
                    .map(|v| v.iter().rev().take(3).sum::<f64>() / (3.0 * 5.0))
                    .sum()
            };
            for (abbr, m) in &states {
                let p = |ks: &[&str]| annual(rate(m, ks), 1.0);
                let h: BTreeMap<String, f64> = [
                    ("storm", 0.0),
                    ("flood", p(&["rain", "landslide"])),
                    ("quake", 0.0),
                    ("fire", 0.0),
                    ("drought", p(&["drought"])),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
                out.entry(abbr.clone()).or_default().hazards = Some(h);
            }
        }
    }
    let infra: Option<Infra> = load(dir, "infrastructure.json");
    let res: Option<Resources> = load(dir, "resources.json");
    let won: Option<Wonders> = load(dir, "wonders.json");
    let mil: Option<Military> = load(dir, "military.json");
    let hubs_real = infra.is_some() || res.is_some() || won.is_some();
    let hub = |out: &mut BTreeMap<String, ExtraRegion>, st: &Option<String>, k: HubKind| {
        if let Some(s) = st {
            let e = out.entry(s.clone()).or_default();
            let v = e.hub_sites.get_or_insert_with(Vec::new);
            if !v.contains(&k) {
                v.push(k);
            }
        }
    };
    for p in infra.iter().flat_map(|i| &i.ports) {
        hub(&mut out, &p.state, HubKind::Port);
        if let Some(s) = &p.state {
            out.entry(s.clone()).or_default().port = Some(true);
        }
    }
    if let Some(r) = &res {
        let energy: Vec<&str> = r
            .types
            .iter()
            .filter(|t| t.category.as_deref() == Some("energy"))
            .map(|t| t.id.as_str())
            .collect();
        for i in r.items.iter().filter(|i| energy.contains(&i.ty.as_str())) {
            hub(&mut out, &i.state, HubKind::Plant);
        }
    }
    for w in won.iter().flat_map(|w| &w.wonders) {
        let Some(s) = &w.state else { continue };
        let uni = w.kind.as_deref() == Some("university");
        let e = out.entry(s.clone()).or_default();
        if uni {
            *e.universities.get_or_insert(0) += 1;
            hub(&mut out, &w.state, HubKind::Campus);
        } else {
            *e.culture_sites.get_or_insert(0) += 1;
            // A Park hub is a national park or a heritage site: UNESCO World Heritage listings count
            // even when the port files them as landmarks (all of Brazil's wonders are such sites).
            if matches!(
                w.kind.as_deref(),
                Some("natural" | "recreation" | "monument" | "coastal")
            ) || w.rule.as_deref() == Some("world_heritage")
            {
                hub(&mut out, &w.state, HubKind::Park);
            }
        }
    }
    if let Some(m) = mil {
        for s in m
            .installations
            .iter()
            .filter(|i| i.status.as_deref() != Some("closed"))
            .filter_map(|i| i.state.clone())
        {
            out.entry(s).or_default().military_base = Some(true);
        }
    }
    if let Some(i) = &infra {
        infrastructure_scores(&mut out, i, world);
    }
    wellbeing_scores(&mut out, states);
    let links = freight_links(dir, cc);
    Derived {
        regions: out,
        hazards_real,
        hubs_real,
        links,
    }
}

fn cell(v: &serde_json::Value) -> Option<usize> {
    v.as_u64().map(|c| c as usize)
}

/// Infrastructure 0.5 to 5 from road and rail links per hex (principal roads and main lines count double),
/// scaled between the least and best connected region of the map.
fn infrastructure_scores(out: &mut BTreeMap<String, ExtraRegion>, i: &Infra, world: &World) {
    if i.roads.is_empty() && i.rail.is_empty() {
        return;
    }
    let mut weight = vec![0.0_f64; world.states.len()];
    let mut hexes = vec![0.0_f64; world.states.len()];
    for o in world.owner.iter().filter(|o| **o >= 0) {
        hexes[*o as usize] += 1.0;
    }
    for l in i.roads.iter().chain(&i.rail) {
        let (Some(a), Some(class)) = (l.first().and_then(cell), l.get(2).and_then(|c| c.as_u64()))
        else {
            continue;
        };
        if let Some(o) = world.owner.get(a).filter(|o| **o >= 0) {
            weight[*o as usize] += if class == 0 { 2.0 } else { 1.0 };
        }
    }
    let dens: Vec<Option<f64>> = (0..hexes.len())
        .map(|k| (hexes[k] > 0.0).then(|| weight[k] / hexes[k]))
        .collect();
    let (lo, hi) = dens
        .iter()
        .flatten()
        .fold((f64::MAX, f64::MIN), |(l, h), d| (l.min(*d), h.max(*d)));
    if hi <= lo {
        return;
    }
    for (k, d) in dens.iter().enumerate() {
        if let Some(d) = d {
            let score = 0.5 + 4.5 * (d - lo) / (hi - lo);
            out.entry(world.states[k].abbr.clone())
                .or_default()
                .infrastructure = Some((score * 100.0).round() / 100.0);
        }
    }
}

type Metric = (fn(&StateRow) -> Option<f64>, bool);

/// Wellbeing 0 to 100: mean percentile rank of median income (higher better), unemployment and rent
/// burden (lower better), over the regions that report at least two of them.
fn wellbeing_scores(out: &mut BTreeMap<String, ExtraRegion>, states: &[StateRow]) {
    let metrics: [Metric; 3] = [
        (|s| s.median_income, true),
        (|s| s.unemployment, false),
        (|s| s.rent_burden, false),
    ];
    let mut sum = vec![0.0_f64; states.len()];
    let mut n = vec![0_u32; states.len()];
    for (f, higher_better) in metrics {
        let vals: Vec<(usize, f64)> = states
            .iter()
            .enumerate()
            .filter_map(|(i, s)| f(s).map(|v| (i, v)))
            .collect();
        if vals.len() < 2 {
            continue;
        }
        for (i, v) in &vals {
            let below = vals
                .iter()
                .filter(|(_, w)| if higher_better { w < v } else { w > v })
                .count();
            sum[*i] += 100.0 * below as f64 / (vals.len() - 1) as f64;
            n[*i] += 1;
        }
    }
    for (i, s) in states.iter().enumerate() {
        if n[i] >= 2 {
            out.entry(s.abbr.clone()).or_default().wellbeing =
                Some((sum[i] / f64::from(n[i])).round());
        }
    }
}

/// Aggregate the top freight routes (`trade.json`) into one link per pair of states.
fn freight_links(dir: &Path, cc: &str) -> Vec<LinkData> {
    let Some(t) = load::<Trade>(dir, "trade.json") else {
        return Vec::new();
    };
    let state_of = |z: &str| {
        t.zones
            .iter()
            .find(|x| x.id == z)
            .and_then(|x| x.states.first().cloned())
    };
    let mut agg: BTreeMap<(String, String), (f64, f64, f64)> = BTreeMap::new(); // value, best value, its km
    for r in &t.routes {
        let (Some(a), Some(b)) = (state_of(&r.a), state_of(&r.b)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let key = if a < b { (a, b) } else { (b, a) };
        let e = agg.entry(key).or_insert((0.0, 0.0, r.dist_km));
        e.0 += r.value_musd;
        if r.value_musd > e.1 {
            e.1 = r.value_musd;
            e.2 = r.dist_km;
        }
    }
    agg.into_iter()
        .map(|((a, b), (v, _, km))| LinkData {
            a: TerritoryId::new(format!("{cc}-{}", a.to_lowercase())),
            b: TerritoryId::new(format!("{cc}-{}", b.to_lowercase())),
            distance_km: km,
            freight: v,
        })
        .collect()
}
