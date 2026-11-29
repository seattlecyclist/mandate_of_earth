//! World stores. The Postgres run needs `MOE_WORLD_TEST_DATABASE_URL`.

use mandate_mcp_gateway::world::PgWorld;
use mandate_types::mocks::MemoryWorld;
use mandate_types::services::WorldStore;
use mandate_types::{CivLook, Error, MatchId, MatchInfluence, PlayerId, Share};

fn look(c: &str) -> CivLook {
    CivLook {
        color: c.into(),
        emblem: "star".into(),
    }
}

fn played(id: &str, country: &str, era: &str, shares: &[(&str, u32)]) -> MatchInfluence {
    MatchInfluence {
        match_id: MatchId::new(id),
        country: country.into(),
        era: era.into(),
        influence: shares
            .iter()
            .map(|(c, p)| Share {
                civ: (*c).into(),
                share_permille: *p,
            })
            .collect(),
    }
}

fn contract(w: &dyn WorldStore, tag: &str) {
    let era = &format!("T{tag}");
    let (a, b) = (
        PlayerId::new(format!("pa{tag}")),
        PlayerId::new(format!("pb{tag}")),
    );
    let (ia, lr) = (format!("Iron {tag}"), format!("Lagos {tag}"));
    // Civilizations: one per player, names unique, house names reserved.
    w.save_civ(&a, &ia, &look("#c0392b")).unwrap();
    w.save_civ(&b, &lr, &look("#2e86c1")).unwrap();
    assert!(matches!(
        w.save_civ(&b, &ia, &look("#000000")),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        w.save_civ(&b, "The Steward", &look("#000000")),
        Err(Error::Invalid(_))
    ));
    // Same name by key: case, spacing and look-alike digits don't make it new.
    assert!(matches!(
        w.save_civ(&b, &ia.to_uppercase().replace('I', "1"), &look("#000000")),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        w.save_civ(&b, "mike@example.com", &look("#000000")),
        Err(Error::Invalid(_))
    ));
    w.save_civ(&a, &format!("  {ia} "), &look("#aa0000"))
        .unwrap();
    assert_eq!(w.civ_of(&a).unwrap(), Some(ia.clone()));
    // A first change is free, the next within a day is refused.
    let c = PlayerId::new(format!("pc{tag}"));
    w.save_civ(&c, &format!("Tide {tag}"), &look("#000000"))
        .unwrap();
    w.save_civ(&c, &format!("Delta {tag}"), &look("#000000"))
        .unwrap();
    assert!(matches!(
        w.save_civ(&c, &format!("Marsh {tag}"), &look("#000000")),
        Err(Error::Limit(_))
    ));
    assert_eq!(
        w.owner_of(&format!("delta {tag}")).unwrap(),
        Some(c.clone())
    );
    assert_eq!(w.owner_of(&lr).unwrap(), Some(b.clone()));
    let looks = w.looks(&[ia.clone(), "nobody".into()]).unwrap();
    assert_eq!(looks.len(), 1);
    assert_eq!(looks[&ia].color, "#aa0000");
    // Influence: averaged per country, a match counted once.
    let m1 = played(&format!("m1{tag}"), "us", era, &[(&ia, 600), (&lr, 400)]);
    w.record_match(&m1).unwrap();
    w.record_match(&m1).unwrap();
    w.record_match(&played(&format!("m2{tag}"), "us", era, &[(&ia, 300)]))
        .unwrap();
    w.record_match(&played(&format!("m3{tag}"), "us", "other", &[(&lr, 1000)]))
        .unwrap();
    let t = w.tallies(era).unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].matches, 2);
    let by = |c: &str| {
        t[0].shares
            .iter()
            .find(|s| s.civ == c)
            .unwrap()
            .share_permille
    };
    assert_eq!((by(&ia), by(&lr)), (450, 200));
}

#[test]
fn memory_store_keeps_the_contract() {
    contract(&MemoryWorld::default(), "mem");
}

#[test]
fn postgres_store_keeps_the_contract() {
    let Ok(url) = std::env::var("MOE_WORLD_TEST_DATABASE_URL") else {
        eprintln!("MOE_WORLD_TEST_DATABASE_URL unset: skipped");
        return;
    };
    // Letters only: agent names may hold at most four digits.
    let tag: String = std::process::id()
        .to_string()
        .bytes()
        .map(|d| (b'a' + d - b'0') as char)
        .collect();
    contract(&PgWorld::connect(&url).unwrap(), &tag);
}
