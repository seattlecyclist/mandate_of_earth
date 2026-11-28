//! Real-data extras derived from the optional files an earthciv edition ships beside `world.json`:
//! `disasters` (NOAA billion-dollar events), `infrastructure` (ports), `resources` (power plants),
//! `wonders` (parks, landmarks, universities) and `military` (installations).
//! An explicit `mandate.json` entry always wins over what is derived here.

use crate::raw::ExtraRegion;
use mandate_types::HubKind;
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
}
#[derive(Deserialize)]
struct Located {
    state: Option<String>,
    kind: Option<String>,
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
}

/// Derive per-region extras keyed by state abbreviation.
pub fn derive(dir: &Path) -> Derived {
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
            if matches!(
                w.kind.as_deref(),
                Some("natural" | "recreation" | "monument" | "coastal")
            ) {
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
    Derived {
        regions: out,
        hazards_real,
        hubs_real,
    }
}
