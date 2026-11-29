//! Map adapter: loads an earthciv/usaciv-family edition (`web/data`) into the engine's minimal
//! game map, grades its readiness (bronze, silver, gold) and records attribution and licence.
//!
//! Output is integer fixed-point only and ordered (`BTreeMap`, sorted regions), so the same
//! input always yields byte-identical JSON.

mod build;
mod derive;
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
                ..Default::default()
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

    /// A fresh, empty scratch dir: unique per call (pid, counter, time) and cleared first, so a
    /// reused pid, a parallel test or a leftover from an earlier run can never share its files.
    fn scratch(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let d = std::env::temp_dir().join(format!(
            "adapter-{tag}-{}-{}-{nanos}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn missing_population_is_an_error() {
        let d = scratch("nopop");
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

    fn derived_dir() -> PathBuf {
        let d = scratch("derive");
        for f in ["world.json", "states.json", "nation.json", "cities.json"] {
            std::fs::copy(fixture().join(f), d.join(f)).unwrap();
        }
        let w = |n: &str, c: &str| std::fs::write(d.join(n), c).unwrap();
        w(
            "disasters.json",
            r#"{"noaa":{"years":[2000,2019],"states":{"AA":{"count":{"drought":10,"flooding":5,"severe_storm":15,"tropical_cyclone":5,"wildfire":0}}}}}"#,
        );
        // Cells 4..=9 belong to AA (owner 0), 6,7 and 10 to BB. AA has three links, BB one.
        w(
            "infrastructure.json",
            r#"{"ports":[{"state":"AA"}],"roads":[[4,5,0,"I-1"],[5,8,1,null]],"rail":[[8,9,0]]}"#,
        );
        w(
            "trade.json",
            r#"{"zones":[{"id":"z1","states":["AA"]},{"id":"z2","states":["BB"]}],"routes":[{"a":"z1","b":"z2","value_musd":900.0,"dist_km":150.0},{"a":"z2","b":"z1","value_musd":100.0,"dist_km":160.0},{"a":"z1","b":"z1","value_musd":5.0,"dist_km":1.0}]}"#,
        );
        w(
            "states.json",
            r#"[{"abbr":"AA","name":"Alpha","population":3000000,"gdp":300000000000,"median_income":90000,"unemployment":0.03,"rent_burden":0.2,"jobs":{"agriculture":100}},{"abbr":"BB","name":"Beta","population":1000000,"gdp":null,"median_income":50000,"unemployment":0.06,"rent_burden":0.3,"jobs":{"agriculture":null}},{"abbr":"CC","name":"G","population":1,"gdp":1,"jobs":{}}]"#,
        );
        w(
            "resources.json",
            r#"{"types":[{"id":"nuclear","category":"energy"},{"id":"mine","category":"other"}],"items":[{"type":"nuclear","state":"BB"},{"type":"mine","state":"AA"}]}"#,
        );
        w(
            "wonders.json",
            r#"{"wonders":[{"state":"AA","kind":"university"},{"state":"AA","kind":"natural"},{"state":"BB","kind":"landmark","rule":"world_heritage"},{"state":"AA","kind":"landmark","rule":"landmark"}]}"#,
        );
        w(
            "military.json",
            r#"{"installations":[{"state":"BB","status":"act"},{"state":"AA","status":"closed"}]}"#,
        );
        d
    }

    #[test]
    fn derives_hazards_and_hubs_from_edition_files() {
        let m = load_edition(&derived_dir(), &port("tiny"), &Options::default()).unwrap();
        let (a, b) = (&m.map.regions[0], &m.map.regions[1]);
        // 20 years: storm 20 events -> rate 1 -> 0.5; flood 5 -> 0.25 -> 0.2; drought 10 -> 0.5 -> 0.333
        assert_eq!(a.hazard_annual, [0.5, 0.2, 0.0, 0.0, 0.333]);
        assert_eq!(b.hazard_annual, [0.0; 5], "no events listed means none");
        assert_eq!(a.hub_sites, [HubKind::Port, HubKind::Campus, HubKind::Park]);
        assert_eq!(
            (a.port, a.universities, a.culture_sites, a.military_base),
            (true, 1, 2, false)
        );
        assert_eq!(
            b.hub_sites,
            [HubKind::Plant, HubKind::Park],
            "a World Heritage landmark is a Park hub; an ordinary landmark (region AA) is not"
        );
        assert!(b.military_base && b.culture_sites == 1);
        assert_eq!(a.culture_sites, 2,);
        assert!(!b
            .fallbacks
            .iter()
            .any(|f| f == "hazards" || f == "hub_sites"));
    }

    #[test]
    fn mandate_json_overrides_derived() {
        let d = derived_dir();
        std::fs::write(
            d.join("mandate.json"),
            r#"{"regions":{"AA":{"hazards":{"quake":0.3},"hub_sites":["park"]}}}"#,
        )
        .unwrap();
        let m = load_edition(&d, &port("tiny"), &Options::default()).unwrap();
        assert_eq!(
            m.map.regions[0].hazard_annual,
            [0.5, 0.2, 0.3, 0.0, 0.333],
            "explicit quake merges with derived others"
        );
        assert_eq!(m.map.regions[0].hub_sites, [HubKind::Park]);
    }

    fn world_dir(world: &str) -> PathBuf {
        let d = scratch("hostile");
        for f in ["states.json", "nation.json"] {
            std::fs::copy(fixture().join(f), d.join(f)).unwrap();
        }
        std::fs::write(d.join("world.json"), world).unwrap();
        d
    }

    #[test]
    fn hostile_grids_are_rejected_not_panicked_on() {
        let big = usize::MAX / 2 + 2; // cols * 2 wraps to 0 in release builds
        for (grid, why) in [
            (
                format!(r#"{{"cols":{big},"rows":2}}"#),
                "overflowing product",
            ),
            (
                r#"{"cols":4096,"rows":4096}"#.to_string(),
                "over the cell cap",
            ),
            (r#"{"cols":0,"rows":5}"#.to_string(), "zero side"),
            (
                r#"{"cols":1000000,"rows":1}"#.to_string(),
                "side over the cap",
            ),
        ] {
            let w = format!(r#"{{"grid":{grid},"owner":[],"states":[]}}"#);
            let e = load_edition(&world_dir(&w), &port("tiny"), &Options::default()).unwrap_err();
            assert!(
                matches!(e, mandate_types::Error::Invalid(_)),
                "{why}: {e:?}"
            );
        }
    }

    #[test]
    fn owner_index_past_the_state_list_is_rejected() {
        let w = r#"{"grid":{"cols":2,"rows":1},"owner":[0,7],"states":[{"abbr":"AA"}]}"#;
        let e = load_edition(&world_dir(w), &port("tiny"), &Options::default()).unwrap_err();
        assert!(matches!(e, mandate_types::Error::Invalid(m) if m.contains("missing state")));
        let w =
            r#"{"grid":{"cols":2,"rows":1},"owner":[0,0],"relief":[1],"states":[{"abbr":"AA"}]}"#;
        assert!(
            load_edition(&world_dir(w), &port("tiny"), &Options::default()).is_err(),
            "relief length"
        );
    }

    /// The other countries (`tools/build_world_maps.sh`): real data, redistributable, split into
    /// finer regions that are each one connected piece of the country and all reachable.
    #[test]
    fn world_maps_are_playable() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/maps");
        for (name, lo, hi) in [
            ("canada", 50, 80),
            ("germany", 60, 90),
            ("france", 90, 100),
            ("italy", 100, 115),
            ("poland", 60, 90),
            ("turkey", 81, 100),
            ("thailand", 77, 95),
            ("peru", 40, 70),
        ] {
            let m: mandate_types::MapData =
                serde_json::from_slice(&std::fs::read(dir.join(format!("{name}.json"))).unwrap())
                    .unwrap();
            let meta: MapMeta = serde_json::from_slice(
                &std::fs::read(dir.join(format!("{name}.meta.json"))).unwrap(),
            )
            .unwrap();
            assert!(
                (lo..=hi).contains(&m.regions.len()),
                "{name}: {}",
                m.regions.len()
            );
            assert!(
                meta.licence.redistributable && !meta.attribution.is_empty(),
                "{name}"
            );
            let ids: std::collections::BTreeSet<_> = m.regions.iter().map(|r| &r.id).collect();
            assert_eq!(ids.len(), m.regions.len(), "{name} ids are unique");
            let names: std::collections::BTreeSet<_> = m.regions.iter().map(|r| &r.name).collect();
            assert_eq!(names.len(), m.regions.len(), "{name} names are unique");
            let total: f64 = m.regions.iter().map(|r| r.population).sum();
            for r in &m.regions {
                assert!(r.population > 0.0 && r.output > 0.0, "{}", r.id.0);
                assert!(
                    r.population < 0.2 * total,
                    "{} is a fifth of {name}",
                    r.id.0
                );
                assert!(r.neighbors.iter().all(|n| ids.contains(n)), "{}", r.id.0);
            }
            // Every region reachable over land borders from the first.
            let mut seen = std::collections::BTreeSet::from([&m.regions[0].id]);
            let mut todo = vec![&m.regions[0]];
            while let Some(r) = todo.pop() {
                for n in &r.neighbors {
                    if seen.insert(n) {
                        todo.push(m.regions.iter().find(|x| &x.id == n).unwrap());
                    }
                }
            }
            assert_eq!(
                seen.len(),
                m.regions.len(),
                "{name}: every region reachable"
            );
            assert!(
                m.cuts.iter().filter(|c| c.blocs.len() == 4).count() >= 5,
                "{name} cuts"
            );
        }
    }

    /// The committed maps (`data/maps`, built by `tools/build_maps.sh`) must load as engine `MapData`
    /// and be internally consistent: what `moe balance --maps` relies on.
    #[test]
    fn committed_maps_are_valid_map_data() {
        for (name, regions) in [("us", 142), ("brazil", 27)] {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/maps");
            let m: mandate_types::MapData =
                serde_json::from_slice(&std::fs::read(dir.join(format!("{name}.json"))).unwrap())
                    .unwrap();
            let meta: MapMeta = serde_json::from_slice(
                &std::fs::read(dir.join(format!("{name}.meta.json"))).unwrap(),
            )
            .unwrap();
            assert_eq!(m.regions.len(), regions, "{name}");
            assert_eq!(
                (meta.readiness, meta.licence.redistributable),
                (Readiness::Gold, true),
                "{name}"
            );
            assert!(!meta.attribution.is_empty(), "{name} credits its data");
            let ids: std::collections::BTreeSet<_> = m.regions.iter().map(|r| &r.id).collect();
            assert!(
                !m.links.is_empty()
                    && m.links
                        .iter()
                        .all(|l| ids.contains(&l.a) && ids.contains(&l.b)),
                "{name} links"
            );
            for r in &m.regions {
                assert!(
                    (r.sectors.iter().sum::<f64>() - 1.0).abs() < 1e-9,
                    "{}",
                    r.id.0
                );
                assert!(
                    r.population > 0.0 && r.output > 0.0 && (1.0..=1.8).contains(&r.terrain),
                    "{}",
                    r.id.0
                );
                assert!(
                    r.neighbors.iter().all(|n| ids.contains(n)),
                    "{} neighbours",
                    r.id.0
                );
                assert!(
                    r.fallbacks.is_empty(),
                    "{} has fallbacks {:?}",
                    r.id.0,
                    r.fallbacks
                );
            }
        }
    }

    /// Brazil (`ciro-maciel/terra-a-vista`, MIT) load test:
    /// `MANDATE_BR_DIR=<repo>/web/data cargo test -p mandate-adapter -- --ignored`.
    #[test]
    #[ignore]
    fn real_brazil_edition() {
        let dir = std::env::var("MANDATE_BR_DIR").expect("MANDATE_BR_DIR");
        let p = Port {
            id: "terra-a-vista".into(),
            name: "Brasil".into(),
            countries: vec!["BR".into()],
            license: Some("MIT".into()),
            repo: "ciro-maciel/terra-a-vista".into(),
            author: Some("ciro-maciel".into()),
        };
        let m = load_edition(Path::new(&dir), &p, &Options::default()).unwrap();
        assert_eq!(m.map.regions.len(), 27);
        assert_eq!(m.meta.readiness, Readiness::Gold);
        assert!(m.map.regions.iter().all(|r| r.neighbors.len() <= 10));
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
        assert_eq!(m.meta.readiness, Readiness::Gold);
        assert!(m
            .map
            .regions
            .iter()
            .all(|r| (r.sectors.iter().sum::<f64>() - 1.0).abs() < 1e-9));
    }
}
