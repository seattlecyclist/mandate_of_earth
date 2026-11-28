//! Run one match on the synthetic map and print a season-by-season summary.
//! `cargo run -p mandate-engine --example sim -- [seed] [idle|war]`

use mandate_engine::{testmap, Map, Match, MomentInput, Policy, PolicyInput, SeasonEvent, Tuning};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(42);
    let mode = args.get(2).map(String::as_str).unwrap_or("");
    let map = Arc::new(Map::load(&testmap::grid(10, 8, 7)).expect("map"));
    let mut m = Match::new(map, Arc::new(Tuning::default()), seed, 4).expect("match");
    if mode == "idle" {
        for b in 0..4 {
            m.apply(
                b,
                MomentInput::Policy {
                    policy: Policy::idle(),
                },
            )
            .expect("idle");
        }
    }
    if mode == "war" {
        let p: PolicyInput = serde_json::from_str(
            r#"{"weights":{"military":0.8,"invest":0.2},"sector_focus":["making"]}"#,
        )
        .expect("json");
        m.set_policy(0, &p).expect("policy");
        m.apply(0, MomentInput::DeclareWar { target: 1 })
            .expect("war");
        println!("bloc A declares war on bloc B\n");
    }
    println!("season  output per bloc, bn/season        regions per bloc   events");
    while let Ok(ev) = m.step() {
        let s = m.state();
        let ys: String = (0..4)
            .map(|b| format!("{:>8.1}", s.bloc_output(b).to_f64() / 1000.0))
            .collect();
        let rs: String = (0..4)
            .map(|b| {
                format!(
                    "{:>4}",
                    s.regions.iter().filter(|r| r.owner as usize == b).count()
                )
            })
            .collect();
        let count = |f: fn(&SeasonEvent) -> bool| ev.iter().filter(|e| f(e)).count();
        let shocks = count(|e| matches!(e, SeasonEvent::Shock { .. }));
        let won = count(|e| matches!(e, SeasonEvent::Assault { won: true, .. }));
        let lost = count(|e| matches!(e, SeasonEvent::Assault { won: false, .. }));
        let war = if won + lost > 0 {
            format!("  battles won {won} lost {lost}")
        } else {
            String::new()
        };
        println!("{:>6}  {ys}  {rs}   shocks {shocks:>2}{war}", s.season);
    }
    println!("\nfinal state hash {:016x}", m.state().hash());
    match m.outcome() {
        Some(o) => println!(
            "bloc {} wins by {:?} in season {}",
            (b'A' + o.winner) as char,
            o.path,
            o.season
        ),
        None => println!("no early victory: placings by score"),
    }
    for st in m.standings() {
        println!(
            "  {}. bloc {}  score {:>7.2}  growth {:>7.2}  wellbeing {:>6.2}  resilience {:>6.2}  pledges {:>5.1}",
            st.place, (b'A' + st.bloc) as char, st.score.to_f64(), st.growth.to_f64(), st.wellbeing.to_f64(), st.resilience.to_f64(), st.pledges.to_f64()
        );
    }
}
