//! Map adapter: loads an earthciv/usaciv-family edition (`web/data`) into the engine's minimal
//! game map, grades its readiness (bronze, silver, gold) and records attribution and licence.
//!
//! Output is integer fixed-point only and ordered (`BTreeMap`, sorted regions), so the same
//! input always yields byte-identical JSON.

mod build;
mod model;
mod raw;
mod readiness;

pub use build::{load_edition, Options};
pub use model::{GameMap, Licence, MapMeta, Readiness};
pub use raw::Port;
pub use readiness::{grade, ReadinessReport};

#[cfg(test)]
mod tests {
    use super::*;
    use mandate_types::{HubKind, TerritoryId};
    use std::path::{Path, PathBuf};

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/fixtures/tiny")
    }
    fn port(id: &str) -> Port {
        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture().join("ports.json")).unwrap()).unwrap();
        let e = v["ports"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()
            .clone();
        serde_json::from_value(e).unwrap()
    }
    fn tiny() -> GameMap {
        load_edition(&fixture(), &port("tiny"), &Options::default()).unwrap()
    }

    #[test]
    fn loads_regions_hexes_and_drops_empty() {
        let m = tiny();
        let ids: Vec<_> = m.map.regions.iter().map(|r| r.id.0.as_str()).collect();
        assert_eq!(ids, ["ty-aa", "ty-bb"]);
        assert_eq!(
            m.meta.hexes[&TerritoryId::new("ty-aa")],
            ["h:0:1", "h:1:1", "h:0:2", "h:1:2"]
        );
        assert!(m.meta.warnings.iter().any(|w| w.contains("CC: no hexes")));
        assert_eq!((m.map.id.as_str(), m.meta.hex_km), ("ty", 25));
        assert!((m.map.trend_growth_annual - 0.005).abs() < 1e-12);
    }

    #[test]
    fn real_columns_map_to_engine_units() {
        let m = tiny();
        let a = &m.map.regions[0];
        assert_eq!(a.output, 300_000.0); // millions
        assert_eq!(a.largest_city, 1_200_000.0);
        assert!((a.sectors.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!((a.sectors[0] - 100.0 / 1000.0).abs() < 1e-12); // public_admin left out
        assert!((a.terrain - (1.0 + 0.8 * 0.5 / 3.0)).abs() < 1e-12); // relief 0,2,0,0 -> mean 0.5
        assert_eq!(a.hazard_annual, [0.02, 0.07, 0.0, 0.01, 0.12]);
        assert_eq!(a.hub_sites, [HubKind::Port, HubKind::Campus]);
        assert!(a.port && a.military_base && a.universities == 4);
        assert!(a.lq.iter().all(|x| (0.2..=5.0).contains(x)));
    }

    #[test]
    fn borders_come_from_hex_adjacency() {
        let m = tiny();
        assert_eq!(m.map.regions[0].neighbors, [TerritoryId::new("ty-bb")]);
        assert_eq!(m.map.regions[1].neighbors, [TerritoryId::new("ty-aa")]);
    }

    #[test]
    fn fallbacks_are_listed_and_grade_is_bronze() {
        let m = tiny();
        let b = &m.map.regions[1];
        assert!(
            b.fallbacks.iter().any(|f| f == "output") && b.fallbacks.iter().any(|f| f == "sectors")
        );
        assert_eq!(m.meta.readiness, Readiness::Bronze);
        assert!(m.meta.notes.iter().any(|n| n.contains("approximate data")));
        assert!(m
            .meta
            .warnings
            .iter()
            .any(|w| w.contains("ty-bb: gdp missing")));
    }

    #[test]
    fn grades_rise_with_real_columns() {
        let mut m = tiny().map;
        for r in &mut m.regions {
            r.fallbacks.clear();
        }
        assert_eq!(grade(&m).level, Readiness::Gold);
        m.links.clear();
        assert_eq!(grade(&m).level, Readiness::Silver);
        m.regions[0].fallbacks.push("hazards".into());
        assert_eq!(
            grade(&m).level,
            Readiness::Bronze,
            "75% of population is real: below the 90% bar"
        );
    }

    #[test]
    fn links_to_unknown_regions_are_dropped() {
        let m = tiny();
        assert_eq!(m.map.links.len(), 1);
    }

    #[test]
    fn unlicensed_port_is_refused_unless_dev_override() {
        let err = load_edition(&fixture(), &port("nolicence"), &Options::default()).unwrap_err();
        assert!(matches!(err, mandate_types::Error::Forbidden(_)));
        let ok = load_edition(
            &fixture(),
            &port("nolicence"),
            &Options {
                allow_unlicensed: true,
            },
        )
        .unwrap();
        assert!(!ok.meta.licence.redistributable);
    }

    #[test]
    fn attribution_is_deduped_and_output_is_deterministic() {
        let (a, b) = (tiny(), tiny());
        assert_eq!(
            a.meta.attribution,
            [
                "Test Bureau, Fixture GDP (Public domain)",
                "Test Bureau, Fixture census (Public domain)"
            ]
        );
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
    }

    #[test]
    fn engine_can_read_what_we_write() {
        let j = serde_json::to_string(&tiny().map).unwrap();
        let back: mandate_types::MapData = serde_json::from_str(&j).unwrap();
        assert_eq!(back.regions.len(), 2);
        assert!((back.regions[1].output - tiny().map.regions[1].output).abs() < 1e-6);
    }

    #[test]
    fn missing_population_is_an_error() {
        let d = std::env::temp_dir().join(format!("adapter-nopop-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["world.json", "nation.json"] {
            std::fs::copy(fixture().join(f), d.join(f)).unwrap();
        }
        std::fs::write(
            d.join("states.json"),
            r#"[{"abbr":"AA","name":"A","population":null,"gdp":1,"jobs":{}}]"#,
        )
        .unwrap();
        let e = load_edition(&d, &port("tiny"), &Options::default()).unwrap_err();
        assert!(matches!(e, mandate_types::Error::Invalid(_)));
    }

    /// Real-data smoke test: `MANDATE_US_DIR=<earthciv web/data/us> cargo test -p mandate-adapter -- --ignored`.
    #[test]
    #[ignore]
    fn real_us_edition() {
        let dir = std::env::var("MANDATE_US_DIR").expect("MANDATE_US_DIR");
        let p = Port {
            id: "us".into(),
            name: "United States".into(),
            countries: vec!["US".into()],
            license: Some("MIT".into()),
            repo: "earthciv/earthciv".into(),
            author: Some("karpathy".into()),
        };
        let m = load_edition(Path::new(&dir), &p, &Options::default()).unwrap();
        assert_eq!(m.map.regions.len(), 48); // DC has no hexes
        assert!(m
            .map
            .regions
            .iter()
            .all(|r| (r.sectors.iter().sum::<f64>() - 1.0).abs() < 1e-9));
    }
}
