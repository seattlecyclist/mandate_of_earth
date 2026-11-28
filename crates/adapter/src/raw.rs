#![allow(missing_docs)]
//! Input shapes of the usaciv/earthciv data contract (v2 and v3). Only what we read.

use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    #[serde(default)]
    pub radius: f64,
}

#[derive(Deserialize)]
pub struct World {
    pub grid: Grid,
    pub owner: Vec<i32>,
    #[serde(default)]
    pub relief: Vec<u8>,
    pub states: Vec<StateName>,
}

#[derive(Deserialize)]
pub struct City {
    pub states: Vec<String>,
    pub population: Option<f64>,
}

#[derive(Deserialize)]
pub struct StateName {
    pub abbr: String,
}

#[derive(Deserialize)]
pub struct StateRow {
    pub abbr: String,
    pub name: String,
    pub population: Option<f64>,
    pub gdp: Option<f64>,
    pub median_income: Option<f64>,
    pub unemployment: Option<f64>,
    pub rent_burden: Option<f64>,
    #[serde(default)]
    pub jobs: BTreeMap<String, Option<f64>>,
}

#[derive(Deserialize)]
pub struct Nation {
    pub nation: NationRow,
}

#[derive(Deserialize)]
pub struct NationRow {
    pub population: Option<f64>,
    pub gdp: Option<f64>,
    pub growth: Option<f64>,
    pub growth_years: Option<[u32; 2]>,
    #[serde(default)]
    pub jobs: BTreeMap<String, Option<f64>>,
}

#[derive(Deserialize)]
pub struct Source {
    pub title: String,
    pub publisher: String,
    pub license: Option<String>,
}

/// Optional per-edition overlay (`mandate.json`) carrying what the usaciv format lacks.
#[derive(Deserialize, Default)]
pub struct Extras {
    #[serde(default)]
    pub regions: BTreeMap<String, ExtraRegion>,
    #[serde(default)]
    pub links: Vec<mandate_types::LinkData>,
}

#[derive(Deserialize, Default, Clone)]
pub struct ExtraRegion {
    /// Annual odds by hazard name (storm, flood, quake, fire, drought).
    pub hazards: Option<BTreeMap<String, f64>>,
    pub hub_sites: Option<Vec<mandate_types::HubKind>>,
    pub wellbeing: Option<f64>,
    pub infrastructure: Option<f64>,
    pub military_base: Option<bool>,
    pub port: Option<bool>,
    pub culture_sites: Option<u32>,
    pub universities: Option<u32>,
}

/// Entry of earthciv `ports.json` naming the map's origin.
#[derive(Deserialize, Debug, Clone)]
pub struct Port {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub countries: Vec<String>,
    pub license: Option<String>,
    pub repo: String,
    pub author: Option<String>,
}

impl ExtraRegion {
    /// `over` wins field by field; hazards merge per hazard name.
    pub fn overlaid_with(&self, over: ExtraRegion) -> ExtraRegion {
        let hazards = match (&self.hazards, over.hazards) {
            (Some(a), Some(b)) => Some(a.iter().map(|(k, v)| (k.clone(), *v)).chain(b).collect()),
            (a, b) => b.or_else(|| a.clone()),
        };
        ExtraRegion {
            hazards,
            hub_sites: over.hub_sites.or_else(|| self.hub_sites.clone()),
            wellbeing: over.wellbeing.or(self.wellbeing),
            infrastructure: over.infrastructure.or(self.infrastructure),
            military_base: over.military_base.or(self.military_base),
            port: over.port.or(self.port),
            culture_sites: over.culture_sites.or(self.culture_sites),
            universities: over.universities.or(self.universities),
        }
    }
}
