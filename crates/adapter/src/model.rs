//! Adapter output: the engine's [`MapData`] plus what only the platform needs.

use mandate_types::{MapData, TerritoryId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How much of the game a map can host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Readiness {
    /// Regions, population, output and terrain: ghost practice and unrated rooms.
    Bronze,
    /// Bronze plus real sector mix, output and hazards: rated rooms.
    Silver,
    /// Silver plus freight links, hub sites, infrastructure and wellbeing.
    Gold,
}

/// Where the map data may go, and who must be credited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Licence {
    /// Licence of the port as declared by its maker.
    pub port: String,
    /// True when the licence allows redistributing the map inside the game.
    pub redistributable: bool,
}

/// Provenance and platform metadata for a map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapMeta {
    /// Repository URL of the port the map came from.
    pub source_port: String,
    /// The port's maker.
    pub maker: String,
    /// Hex size in km.
    pub hex_km: u32,
    /// Credit lines for every dataset behind the map, sorted.
    pub attribution: Vec<String>,
    /// Licence of the port.
    pub licence: Licence,
    /// Readiness grade.
    pub readiness: Readiness,
    /// Notes shown with the grade, such as the "approximate data" note.
    pub notes: Vec<String>,
    /// Non-fatal loader findings (regions dropped, fallbacks used).
    pub warnings: Vec<String>,
    /// Hex ids `h:<col>:<row>` per region, for drawing; the engine does not read these.
    pub hexes: BTreeMap<TerritoryId, Vec<String>>,
}

/// An adapted map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameMap {
    /// What the engine loads.
    pub map: MapData,
    /// What the platform keeps beside it.
    pub meta: MapMeta,
}
