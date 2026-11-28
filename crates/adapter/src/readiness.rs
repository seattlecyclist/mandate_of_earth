//! Readiness grading from the fallback lists the loader records on each region.

use crate::model::Readiness;
use mandate_types::MapData;

/// Share of the population (percent) that must carry real data for a grade.
const THRESHOLD_PCT: f64 = 90.0;

/// Grade and the reasons behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadinessReport {
    /// The grade.
    pub level: Readiness,
    /// Plain-language notes.
    pub notes: Vec<String>,
}

fn covered(map: &MapData, ok: impl Fn(&mandate_types::RegionData) -> bool) -> bool {
    let total: f64 = map.regions.iter().map(|r| r.population).sum();
    let have: f64 = map
        .regions
        .iter()
        .filter(|r| ok(r))
        .map(|r| r.population)
        .sum();
    total > 0.0 && have * 100.0 >= total * THRESHOLD_PCT
}

/// Grade a map. Bronze is the floor: the loader guarantees regions, population, output and terrain.
pub fn grade(map: &MapData) -> ReadinessReport {
    let mut notes = Vec::new();
    if map.regions.iter().any(|r| !r.fallbacks.is_empty()) {
        notes.push("approximate data: some columns use fallbacks".to_string());
    }
    let real = |r: &mandate_types::RegionData, cols: &[&str]| {
        !cols.iter().any(|c| r.fallbacks.iter().any(|f| f == c))
    };
    let silver_cols = ["output", "sectors", "hazards"];
    if !covered(map, |r| real(r, &silver_cols)) {
        notes.push(
            "silver needs real output, sector mix and hazards for 90% of population".to_string(),
        );
        return ReadinessReport {
            level: Readiness::Bronze,
            notes,
        };
    }
    let gold_cols = [
        "output",
        "sectors",
        "hazards",
        "hub_sites",
        "wellbeing",
        "infrastructure",
    ];
    if !covered(map, |r| real(r, &gold_cols)) || map.links.is_empty() {
        notes.push("gold needs hub sites, wellbeing, infrastructure and freight links".to_string());
        return ReadinessReport {
            level: Readiness::Silver,
            notes,
        };
    }
    ReadinessReport {
        level: Readiness::Gold,
        notes,
    }
}
