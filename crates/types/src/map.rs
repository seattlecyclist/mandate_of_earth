//! Game map contract: what the adapter (workstream B) produces and the engine (A) loads.
//!
//! Values are plain `f64` taken from real data. The engine quantizes them to
//! fixed point once, at load, so every later step is integer-only and replays
//! bit-identically on native and WASM. Optional columns have serde defaults;
//! the adapter records which ones it filled with a fallback in
//! [`RegionData::fallbacks`].

use crate::ids::TerritoryId;

/// Number of economic sectors.
pub const SECTORS: usize = 6;
/// Number of hazard kinds.
pub const HAZARDS: usize = 5;

/// Economic sectors, in the index order used by every `[_; SECTORS]` array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sector {
    /// Agriculture, forestry, fishing.
    Farming = 0,
    /// Manufacturing and construction. Feeds armies.
    Making = 1,
    /// Trade, logistics, finance.
    Trade = 2,
    /// Knowledge jobs: research, education, tech. Feeds science.
    Know = 3,
    /// Energy and mining.
    Energy = 4,
    /// Tourism and culture.
    Visitors = 5,
}

impl Sector {
    /// All sectors in index order.
    pub const ALL: [Sector; SECTORS] = [
        Sector::Farming,
        Sector::Making,
        Sector::Trade,
        Sector::Know,
        Sector::Energy,
        Sector::Visitors,
    ];
}

/// Hazard kinds, in the index order used by every `[_; HAZARDS]` array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hazard {
    /// Hurricanes, cyclones, severe storms.
    Storm = 0,
    /// River and coastal floods.
    Flood = 1,
    /// Earthquakes.
    Quake = 2,
    /// Wildfire.
    Fire = 3,
    /// Drought and heat.
    Drought = 4,
}

impl Hazard {
    /// All hazards in index order.
    pub const ALL: [Hazard; HAZARDS] = [
        Hazard::Storm,
        Hazard::Flood,
        Hazard::Quake,
        Hazard::Fire,
        Hazard::Drought,
    ];
}

/// Permanent hubs a region can host; `found()` may only build what the data allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HubKind {
    /// University campus or research centre.
    Campus,
    /// Sea or river port.
    Port,
    /// Power plant or mine.
    Plant,
    /// National park or heritage site.
    Park,
}

/// One playable region: a county, province or city cluster.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RegionData {
    /// Stable id, such as `us-tx-harris` or `br-sp`.
    pub id: TerritoryId,
    /// Display name.
    pub name: String,
    /// Residents.
    pub population: f64,
    /// Annual output (GDP or proxy), in millions of the map's currency.
    pub output: f64,
    /// Population of the region's largest city; the bloc capital is its largest city.
    #[serde(default)]
    pub largest_city: f64,
    /// Sector shares of jobs, summing to about 1.
    #[serde(default = "default_sectors")]
    pub sectors: [f64; SECTORS],
    /// Location quotient per sector (0.2 to 5).
    #[serde(default = "default_lq")]
    pub lq: [f64; SECTORS],
    /// Infrastructure score, 0 to 5.
    #[serde(default = "default_infra")]
    pub infrastructure: f64,
    /// Wellbeing, 0 to 100.
    #[serde(default = "default_wellbeing")]
    pub wellbeing: f64,
    /// Annual probability of each hazard, 0 to 1.
    #[serde(default)]
    pub hazard_annual: [f64; HAZARDS],
    /// Terrain defence multiplier, 1.0 (plains) to 1.8 (mountains).
    #[serde(default = "default_terrain")]
    pub terrain: f64,
    /// A real military base is located here.
    #[serde(default)]
    pub military_base: bool,
    /// The region has a sea or major river port.
    #[serde(default)]
    pub port: bool,
    /// National parks and UNESCO sites.
    #[serde(default)]
    pub culture_sites: u32,
    /// Universities and research institutions.
    #[serde(default)]
    pub universities: u32,
    /// Hubs that `found()` may build here.
    #[serde(default)]
    pub hub_sites: Vec<HubKind>,
    /// Regions sharing a land border.
    #[serde(default)]
    pub neighbors: Vec<TerritoryId>,
    /// Names of columns filled from a fallback rather than real data.
    #[serde(default)]
    pub fallbacks: Vec<String>,
}

/// A freight or transport corridor between two regions.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinkData {
    /// One end.
    pub a: TerritoryId,
    /// Other end.
    pub b: TerritoryId,
    /// Distance in km.
    pub distance_km: f64,
    /// Annual freight volume if known (any unit, used relatively).
    #[serde(default)]
    pub freight: f64,
}

/// A whole playable country map.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MapData {
    /// Map id, such as `usa` or `brazil`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Real recent annual real-GDP growth rate (0.02 = 2%), used to calibrate trend growth.
    #[serde(default = "default_trend")]
    pub trend_growth_annual: f64,
    /// Regions; 60 to 150 for a real map.
    pub regions: Vec<RegionData>,
    /// Corridors seeded from freight flows; may be empty (engine falls back to neighbours).
    #[serde(default)]
    pub links: Vec<LinkData>,
    /// Vetted starting cuts, found by `moe cuts`: a match with as many blocs as a cut
    /// has plays on one of them (picked by seed) instead of cutting the map itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<CutData>,
    /// Per-country balance: how much harder (above 1) or easier (below 1) each
    /// victory path is on this map than the tuned default, found by `moe balance`.
    #[serde(default, skip_serializing_if = "MapBalance::is_default")]
    pub balance: MapBalance,
}

/// Per-map multipliers on the victory bars (1 = the tuned default).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MapBalance {
    /// Multiplies the share of rival land Dominion needs.
    pub dominion: f64,
    /// Multiplies the research cost of each Frontier stage.
    pub ascendancy: f64,
    /// Multiplies how far Renown must outshine the next rival.
    pub renown: f64,
    /// Multiplies the share gain Prosperity needs.
    pub prosperity: f64,
}

impl Default for MapBalance {
    fn default() -> Self {
        MapBalance {
            dominion: 1.0,
            ascendancy: 1.0,
            renown: 1.0,
            prosperity: 1.0,
        }
    }
}

impl MapBalance {
    /// True when every path is at the tuned default.
    pub fn is_default(&self) -> bool {
        *self == MapBalance::default()
    }
}

/// One starting cut of a map into blocs.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CutData {
    /// Region ids of each bloc.
    pub blocs: Vec<Vec<TerritoryId>>,
    /// Measured spread of win rates between the blocs (highest minus lowest) in scripted matches.
    #[serde(default)]
    pub spread: f64,
}

fn default_sectors() -> [f64; SECTORS] {
    [0.05, 0.2, 0.3, 0.2, 0.05, 0.2]
}
fn default_lq() -> [f64; SECTORS] {
    [1.0; SECTORS]
}
fn default_infra() -> f64 {
    2.0
}
fn default_wellbeing() -> f64 {
    50.0
}
fn default_terrain() -> f64 {
    1.0
}
fn default_trend() -> f64 {
    0.02
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_region_fills_defaults() {
        let j = r#"{"id":"x","name":"X","regions":[{"id":"r1","name":"R1","population":1000,"output":50}]}"#;
        let m: MapData = serde_json::from_str(j).unwrap();
        let r = &m.regions[0];
        assert_eq!(r.terrain, 1.0);
        assert_eq!(r.lq, [1.0; SECTORS]);
        assert_eq!(m.trend_growth_annual, 0.02);
        assert!(m.links.is_empty());
    }
}
