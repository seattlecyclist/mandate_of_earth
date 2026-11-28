//! A scripted diplomatic story: a trade pact, a war, an alliance, a ceasefire, a betrayal and a peace.
//! `cargo run -p mandate-engine --example diplomacy`

use mandate_engine::{testmap, Map, Match, MomentInput, OfferInput, SeasonEvent, Tuning};
use std::sync::Arc;

fn name(b: u8) -> char {
    (b'A' + b) as char
}

fn show(m: &Match, ev: &[SeasonEvent]) {
    for e in ev {
        let line = match e {
            SeasonEvent::WarDeclared { bloc, target } => {
                format!("{} declares war on {}", name(*bloc), name(*target))
            }
            SeasonEvent::OfferMade {
                id,
                from,
                to,
                offer,
            } => format!("offer #{id}: {} -> {}: {offer:?}", name(*from), name(*to)),
            SeasonEvent::OfferAnswered {
                id,
                accepted,
                applied,
            } => format!(
                "offer #{id}: {}",
                if *accepted && *applied {
                    "accepted"
                } else if *accepted {
                    "accepted but terms failed"
                } else {
                    "declined"
                }
            ),
            SeasonEvent::PactBroken { bloc, pact } => {
                format!("{} breaks pact #{pact}", name(*bloc))
            }
            SeasonEvent::Payment { from, to, amount } => {
                format!("{} pays {} {:.1}", name(*from), name(*to), amount.to_f64())
            }
            SeasonEvent::Ceded { region, from, to } => format!(
                "{} cedes {} to {}",
                name(*from),
                m.map().regions[*region as usize].name,
                name(*to)
            ),
            _ => continue,
        };
        println!("  season {:>2}  {line}", m.state().season);
    }
}

fn border(m: &Match, a: u8, b: u8) -> Option<(String, String)> {
    let s = m.state();
    for i in 0..s.regions.len() {
        for &j in &m.map().adj[i] {
            if s.regions[i].owner == a && s.regions[j as usize].owner == b {
                let id = |k: usize| m.map().regions[k].id.0.clone();
                return Some((id(i), id(j as usize)));
            }
        }
    }
    None
}

fn main() {
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).expect("map"));
    let mut m = Match::new(map, Arc::new(Tuning::default()), 42, 4).expect("match");
    for _ in 0..3 {
        m.step().expect("step");
    }
    let (a, b, c) = (0u8, 1u8, 3u8);
    let act = |m: &mut Match, bloc: u8, input: MomentInput| {
        let ev = m.apply(bloc as usize, input).expect("apply");
        show(m, &ev);
    };
    // A and B build a shared corridor, A paying 60%.
    let (ra, rb) = border(&m, a, b).expect("border");
    let id = m
        .offer(
            a as usize,
            b as usize,
            &OfferInput::CorridorPact {
                a: ra,
                b: rb,
                split: 0.6,
            },
        )
        .expect("offer");
    act(
        &mut m,
        b,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    );
    // A truce between B and D.
    let id = m
        .offer(
            b as usize,
            c as usize,
            &OfferInput::BorderTruce { seasons: 8 },
        )
        .expect("offer");
    act(
        &mut m,
        c,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    );
    for _ in 0..5 {
        m.step().expect("step");
    }
    // D betrays the truce and goes to war with B; A joins D.
    let truce = m
        .state()
        .pacts
        .iter()
        .find(|p| p.a == b && p.b == c)
        .map(|p| p.id)
        .expect("truce");
    act(&mut m, c, MomentInput::LeavePact { pact: truce });
    act(&mut m, c, MomentInput::DeclareWar { target: b });
    let id = m
        .offer(c as usize, a as usize, &OfferInput::Alliance { against: b })
        .expect("offer");
    act(
        &mut m,
        a,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    );
    for _ in 0..4 {
        m.step().expect("step");
    }
    // B buys a ceasefire from A with tribute, then makes peace with D by ceding a border region.
    let id = m
        .offer(
            b as usize,
            a as usize,
            &OfferInput::Ceasefire { seasons: 6 },
        )
        .expect("offer");
    act(
        &mut m,
        a,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    );
    let id = m
        .offer(
            b as usize,
            a as usize,
            &OfferInput::Tribute {
                proposer_pays: true,
                share: 0.15,
                seasons: 3,
            },
        )
        .expect("offer");
    act(
        &mut m,
        a,
        MomentInput::Answer {
            offer: id,
            accept: true,
        },
    );
    let (_, rd) = border(&m, c, b)
        .or_else(|| border(&m, a, b))
        .expect("border");
    let cede = OfferInput::Peace { cede: Some(rd) };
    if let Ok(id) = m.offer(b as usize, c as usize, &cede) {
        act(
            &mut m,
            c,
            MomentInput::Answer {
                offer: id,
                accept: true,
            },
        );
    }
    let ev = m.step().expect("step");
    show(&m, &ev);
    println!("\npublic record after season {}:", m.state().season);
    for (i, bl) in m.state().blocs.iter().enumerate() {
        println!(
            "  bloc {}  kept {:>2}  broken {:>2}  at war with {:?}",
            name(i as u8),
            bl.record.kept,
            bl.record.broken,
            (0..4u8)
                .filter(|&o| m.state().at_war(i, o as usize))
                .map(name)
                .collect::<Vec<_>>()
        );
    }
}
