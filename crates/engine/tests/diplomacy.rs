//! Diplomacy: offers, answers, pacts, breaking them, and the record.

use mandate_engine::{
    replay, testmap, Map, Match, MomentInput, OfferInput, PactKind, SeasonEvent, Tuning,
};
use std::sync::Arc;

fn setup() -> (Arc<Map>, Match) {
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap());
    let m = Match::new(map.clone(), Arc::new(Tuning::default()), 42, 4).unwrap();
    (map, m)
}

/// A border pair: (region of bloc a, region of bloc b, a, b).
fn border(m: &Match) -> (String, String, usize, usize) {
    let s = m.state();
    for i in 0..s.regions.len() {
        for &j in &m.map().adj[i] {
            let (a, b) = (
                s.regions[i].owner as usize,
                s.regions[j as usize].owner as usize,
            );
            if a != b {
                let id = |k: usize| m.map().regions[k].id.0.clone();
                return (id(i), id(j as usize), a, b);
            }
        }
    }
    unreachable!()
}

#[test]
fn corridor_pact_builds_a_shared_link_and_counts_as_kept() {
    let (_, mut m) = setup();
    m.step().unwrap(); // fill treasuries
    let (ra, rb, a, b) = border(&m);
    let id = m
        .offer(
            a,
            b,
            &OfferInput::CorridorPact {
                a: ra,
                b: rb,
                split: 0.9,
            },
        )
        .unwrap();
    let ev = m
        .apply(
            b,
            MomentInput::Answer {
                offer: id,
                accept: true,
            },
        )
        .unwrap();
    assert!(
        ev.contains(&SeasonEvent::OfferAnswered {
            id,
            accepted: true,
            applied: true
        }),
        "{ev:?}"
    );
    let s = m.state();
    assert_eq!(s.built.last().unwrap().2, (1 << a) | (1 << b));
    assert_eq!((s.blocs[a].record.kept, s.blocs[b].record.kept), (1, 1));
}

#[test]
fn bad_offers_are_refused_and_only_the_recipient_can_answer() {
    let (_, mut m) = setup();
    let (ra, rb, a, b) = border(&m);
    // Regions swapped: a doesn't own rb.
    assert!(m
        .offer(
            a,
            b,
            &OfferInput::CorridorPact {
                a: rb.clone(),
                b: ra.clone(),
                split: 0.5
            }
        )
        .is_err());
    assert!(
        m.offer(a, b, &OfferInput::Ceasefire { seasons: 3 })
            .is_err(),
        "not at war"
    );
    assert!(m
        .offer(a, a, &OfferInput::FundCoalition { seasons: 3 })
        .is_err());
    let id = m
        .offer(a, b, &OfferInput::FundCoalition { seasons: 3 })
        .unwrap();
    let c = (0..4).find(|&x| x != a && x != b).unwrap();
    m.apply(
        c,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    )
    .unwrap();
    assert!(m.state().pacts.is_empty());
    m.step().unwrap();
    // Offers expire when the season runs.
    m.apply(
        b,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    )
    .unwrap();
    assert!(m.state().pacts.is_empty());
}

#[test]
fn pacts_expire_as_kept_or_are_broken_on_the_record() {
    let (map, mut m) = setup();
    let (_, _, a, b) = border(&m);
    let id = m
        .offer(a, b, &OfferInput::FundCoalition { seasons: 2 })
        .unwrap();
    m.apply(
        b,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    )
    .unwrap();
    let id2 = m
        .offer(a, b, &OfferInput::BorderTruce { seasons: 10 })
        .unwrap();
    m.apply(
        b,
        MomentInput::Answer {
            offer: id2,
            accept: true,
        },
    )
    .unwrap();
    assert_eq!(m.state().pacts.len(), 2);
    m.step().unwrap();
    m.step().unwrap();
    assert_eq!(m.state().pacts.len(), 1, "coalition ran its term");
    assert_eq!(m.state().blocs[a].record.kept, 1);
    let truce = m.state().pacts[0].id;
    m.apply(b, MomentInput::LeavePact { pact: truce }).unwrap();
    assert_eq!(m.state().blocs[b].record.broken, 1);
    m.run_to_end();
    replay(map, Arc::new(Tuning::default()), m.log()).unwrap();
}

#[test]
fn ceasefire_ends_war_and_breaking_it_is_recorded() {
    let (_, mut m) = setup();
    let (_, _, a, b) = border(&m);
    m.apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    let id = m
        .offer(b, a, &OfferInput::Ceasefire { seasons: 5 })
        .unwrap();
    m.apply(
        a,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    )
    .unwrap();
    assert!(!m.state().at_war(a, b));
    assert_eq!(m.state().pacts[0].kind, PactKind::Ceasefire);
    m.apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    assert!(m.state().at_war(a, b));
    assert_eq!(m.state().blocs[a].record.broken, 1);
}

#[test]
fn peace_can_cede_a_region_and_alliance_joins_a_war() {
    let (_, mut m) = setup();
    let (ra, _, a, b) = border(&m);
    let c = (0..4).find(|&x| x != a && x != b).unwrap();
    m.apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    let al = m
        .offer(a, c, &OfferInput::Alliance { against: b as u8 })
        .unwrap();
    m.apply(
        c,
        MomentInput::Answer {
            offer: al,
            accept: true,
        },
    )
    .unwrap();
    assert!(m.state().at_war(c, b));
    let p = m
        .offer(
            a,
            b,
            &OfferInput::Peace {
                cede: Some(ra.clone()),
            },
        )
        .unwrap();
    m.apply(
        b,
        MomentInput::Answer {
            offer: p,
            accept: true,
        },
    )
    .unwrap();
    assert!(!m.state().at_war(a, b));
    let i = m.map().find(&ra).unwrap() as usize;
    assert_eq!(m.state().regions[i].owner as usize, b);
}

#[test]
fn tribute_and_aid_move_treasury() {
    let (_, mut m) = setup();
    let (_, _, a, b) = border(&m);
    m.step().unwrap();
    let id = m
        .offer(
            a,
            b,
            &OfferInput::Tribute {
                proposer_pays: true,
                share: 0.2,
                seasons: 3,
            },
        )
        .unwrap();
    m.apply(
        b,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    )
    .unwrap();
    let ev = m.step().unwrap();
    assert!(ev.iter().any(|e| matches!(e, SeasonEvent::Payment { from, to, .. } if *from as usize == a && *to as usize == b)));
    let before = m.state().blocs[b].treasury;
    let id = m
        .offer(
            a,
            b,
            &OfferInput::AidTransfer {
                share: 0.5,
                after_shock: false,
            },
        )
        .unwrap();
    m.apply(
        b,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    )
    .unwrap();
    assert!(m.state().blocs[b].treasury > before);
}
