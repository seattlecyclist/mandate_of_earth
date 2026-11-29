//! Diplomacy: offers, answers, pacts, breaking them, and the record.

use mandate_engine::{
    diplomacy, replay, testmap, Map, Match, MomentInput, OfferInput, PactKind, SeasonEvent, Tuning,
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

fn agree(m: &mut Match, from: usize, to: usize, o: OfferInput) -> Vec<SeasonEvent> {
    let id = m.offer(from, to, &o).unwrap();
    m.apply(
        to,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    )
    .unwrap()
}

fn regions_of(m: &Match, b: usize) -> Vec<String> {
    let s = m.state();
    (0..s.regions.len())
        .filter(|&i| s.regions[i].owner as usize == b)
        .map(|i| m.map().regions[i].id.0.clone())
        .collect()
}

#[test]
fn defense_pact_drags_the_ally_into_the_war() {
    let (map, mut m) = setup();
    let (_, _, a, b) = border(&m);
    let c = (0..4).find(|&x| x != a && x != b).unwrap();
    agree(&mut m, b, c, OfferInput::DefensePact { seasons: 5 });
    assert_eq!(m.state().pacts[0].kind, PactKind::Defense);
    let ev = m
        .apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    let s = m.state();
    assert!(s.at_war(a, b) && s.at_war(c, a), "the ally joined");
    assert!(s.blocs[c].owed_moment);
    assert!(ev.contains(&SeasonEvent::WarDeclared {
        bloc: c as u8,
        target: a as u8
    }));
    // The defender is not penalised for honouring the pact.
    assert_eq!(diplomacy::trust(s, c), 50);
    // The fourth seat, with no pact, stays out.
    let d = (0..4).find(|&x| x != a && x != b && x != c).unwrap();
    assert!(!s.at_war(d, a));
    m.run_to_end();
    replay(map, Arc::new(Tuning::default()), m.log()).unwrap();
}

#[test]
fn attacking_or_leaving_a_defense_partner_is_a_betrayal() {
    let (_, mut m) = setup();
    let (_, _, a, b) = border(&m);
    let c = (0..4).find(|&x| x != a && x != b).unwrap();
    agree(&mut m, a, b, OfferInput::DefensePact { seasons: 5 });
    agree(&mut m, a, c, OfferInput::DefensePact { seasons: 5 });
    // a attacks its own partner b: the pact breaks, and c (a's partner, not b's) stays out.
    m.apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    let s = m.state();
    assert!(s.at_war(a, b) && !s.at_war(c, a));
    let r = s.blocs[a].record;
    assert_eq!((r.broken, r.betrayals, r.truce_timing), (1, 1, 0));
    assert_eq!(diplomacy::trust(s, a), 50 - 12 - 10);
    // c walks away from its pact with a.
    let p = s
        .pacts
        .iter()
        .find(|p| p.kind == PactKind::Defense)
        .unwrap()
        .id;
    m.apply(c, MomentInput::LeavePact { pact: p }).unwrap();
    let r = m.state().blocs[c].record;
    assert_eq!((r.broken, r.betrayals), (1, 1));
}

#[test]
fn defense_pacts_kept_to_term_raise_trust() {
    let (_, mut m) = setup();
    let (_, _, a, b) = border(&m);
    agree(&mut m, a, b, OfferInput::DefensePact { seasons: 2 });
    m.step().unwrap();
    m.step().unwrap();
    let s = m.state();
    assert!(s.pacts.is_empty());
    let r = s.blocs[a].record;
    assert_eq!((r.kept, r.honoured), (1, 1));
    assert_eq!(diplomacy::trust(s, a), 50 + 3 + 4);
}

#[test]
fn peace_treaty_cedes_regions_and_pays_reparations() {
    let (map, mut m) = setup();
    let (_, _, a, b) = border(&m);
    m.step().unwrap(); // fill treasuries
    m.apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    let cap_b = m.map().regions[m.state().blocs[b].capital as usize]
        .id
        .0
        .clone();
    let mine = regions_of(&m, a);
    let theirs: Vec<String> = regions_of(&m, b)
        .into_iter()
        .filter(|r| *r != cap_b)
        .collect();
    let treaty = |cede: Vec<String>, demand: Vec<String>| OfferInput::PeaceTreaty {
        cede,
        demand,
        reparations: 0.1,
        seasons: 3,
        proposer_pays: false,
    };
    // Never the recipient's capital, never the other side's land in `cede`.
    assert!(m.offer(a, b, &treaty(vec![], vec![cap_b.clone()])).is_err());
    assert!(m
        .offer(a, b, &treaty(vec![theirs[0].clone()], vec![]))
        .is_err());
    let (give, take) = (mine[mine.len() - 1].clone(), theirs[0].clone());
    let ev = agree(&mut m, a, b, treaty(vec![give.clone()], vec![take.clone()]));
    assert!(ev.iter().any(|e| matches!(e, SeasonEvent::Ceded { .. })));
    let s = m.state();
    let owner = |r: &str| s.regions[m.map().find(r).unwrap() as usize].owner as usize;
    assert_eq!((owner(&give), owner(&take)), (b, a));
    assert!(!s.at_war(a, b));
    let kinds: Vec<PactKind> = s.pacts.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [PactKind::Tribute, PactKind::Treaty]);
    let tribute = &s.pacts[0];
    assert_eq!((tribute.a as usize, tribute.b as usize), (b, a), "b pays");
    let ev = m.step().unwrap();
    assert!(ev.iter().any(|e| matches!(
        e,
        SeasonEvent::Payment { from, to, .. } if (*from as usize, *to as usize) == (b, a)
    )));
    // Declaring war during the treaty's term breaks it.
    m.apply(b, MomentInput::DeclareWar { target: a as u8 })
        .unwrap();
    assert_eq!(m.state().blocs[b].record.broken, 1);
    m.run_to_end();
    replay(map, Arc::new(Tuning::default()), m.log()).unwrap();
}

#[test]
fn a_treaty_never_takes_the_givers_last_region() {
    let (_, mut m) = setup();
    let (_, _, a, b) = border(&m);
    m.apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    // Hand all but one of a's regions to b first, then try to cede the last.
    let mine = regions_of(&m, a);
    let s = m.state().clone();
    let mut s2 = s;
    for r in &mine[1..] {
        let i = m.map().find(r).unwrap() as usize;
        s2.regions[i].owner = b as u8;
    }
    let last = OfferInput::PeaceTreaty {
        cede: vec![mine[0].clone()],
        demand: vec![],
        reparations: 0.0,
        seasons: 0,
        proposer_pays: false,
    };
    assert!(diplomacy::validate(m.map(), &s2, a, b, &last).is_none());
    assert!(diplomacy::validate(m.map(), m.state(), a, b, &last).is_some());
}

#[test]
fn embargo_stops_trade_income_and_stacks_across_seats() {
    let (map, mut m) = setup();
    let (_, _, a, b) = border(&m);
    let t = Tuning::default();
    let zero = diplomacy::embargo_losses(&map, &t, m.state());
    assert!(zero.iter().all(|x| !x.is_pos()));
    m.apply(
        a,
        MomentInput::Embargo {
            target: b as u8,
            on: true,
        },
    )
    .unwrap();
    let one = diplomacy::embargo_losses(&map, &t, m.state());
    assert!(one[a].is_pos() && one[b].is_pos(), "trade stops both ways");
    // A second neighbour of b joins by offer: the target loses more.
    let c = (0..4)
        .filter(|&x| x != a && x != b)
        .find(|&c| {
            let s = m.state();
            (0..s.regions.len()).any(|i| {
                s.regions[i].owner as usize == c
                    && map.adj[i]
                        .iter()
                        .any(|&j| s.regions[j as usize].owner as usize == b)
            })
        })
        .expect("another neighbour of b");
    agree(&mut m, a, c, OfferInput::Embargo { against: b as u8 });
    assert!(diplomacy::embargoed(m.state(), c, b));
    let two = diplomacy::embargo_losses(&map, &t, m.state());
    assert!(two[b] > one[b]);
    // The season's income is what falls: the same season with the embargo lifted.
    let mut free = m.clone();
    for x in [a, c] {
        free.apply(
            x,
            MomentInput::Embargo {
                target: b as u8,
                on: false,
            },
        )
        .unwrap();
    }
    assert!(diplomacy::embargo_losses(&map, &t, free.state())
        .iter()
        .all(|x| !x.is_pos()));
    let (mut idle, mut idle_free) = (m.clone(), free.clone());
    for mm in [&mut idle, &mut idle_free] {
        for x in 0..4 {
            mm.apply(
                x,
                MomentInput::Policy {
                    policy: mandate_engine::Policy::idle(),
                },
            )
            .unwrap();
        }
        mm.step().unwrap();
    }
    assert!(idle.state().blocs[b].treasury < idle_free.state().blocs[b].treasury);
    m.run_to_end();
    replay(map, Arc::new(Tuning::default()), m.log()).unwrap();
}

#[test]
fn trust_falls_for_truce_timing() {
    let (_, mut m) = setup();
    let (_, _, a, b) = border(&m);
    let c = (0..4).find(|&x| x != a && x != b).unwrap();
    agree(&mut m, a, b, OfferInput::BorderTruce { seasons: 2 });
    m.step().unwrap();
    m.step().unwrap();
    assert!(m.state().pacts.is_empty(), "the truce lapsed");
    m.apply(a, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    let r = m.state().blocs[a].record;
    assert_eq!((r.kept, r.broken, r.truce_timing), (1, 0, 1));
    assert_eq!(diplomacy::trust(m.state(), a), 50 + 3 - 10);
    // A war on a seat with no recent pact is not truce-timing.
    m.apply(c, MomentInput::DeclareWar { target: b as u8 })
        .unwrap();
    assert_eq!(m.state().blocs[c].record.truce_timing, 0);
}

#[test]
fn old_offer_json_still_reads() {
    let o: mandate_engine::Offer = serde_json::from_str(r#"{"type":"peace","cede":12}"#).unwrap();
    assert_eq!(o, mandate_engine::Offer::Peace { cede: Some(12) });
    let r: mandate_engine::state::Record =
        serde_json::from_str(r#"{"kept":2,"broken":1}"#).unwrap();
    assert_eq!((r.kept, r.honoured, r.betrayals), (2, 0, 0));
}

#[test]
fn lobbying_spends_banked_influence_on_a_voter() {
    let (_, mut m) = setup();
    for _ in 0..3 {
        m.step().unwrap();
    }
    let banked = m.state().blocs[0].influence;
    assert!(banked.is_pos(), "trust alone earns influence");
    let ev = m
        .apply(
            0,
            MomentInput::Lobby {
                voter: 2,
                spend: mandate_engine::Fx::int(1000),
            },
        )
        .unwrap();
    assert!(ev.contains(&SeasonEvent::Lobbied { bloc: 0, voter: 2 }));
    let n = m.state().blocs.len();
    assert_eq!(
        m.state().blocs[0].influence,
        mandate_engine::Fx::ZERO,
        "capped at what it holds"
    );
    assert_eq!(m.state().sway[2 * n], banked);
    // Lobbying yourself does nothing.
    let ev = m
        .apply(
            1,
            MomentInput::Lobby {
                voter: 1,
                spend: mandate_engine::Fx::ONE,
            },
        )
        .unwrap();
    assert!(ev.is_empty());
}
