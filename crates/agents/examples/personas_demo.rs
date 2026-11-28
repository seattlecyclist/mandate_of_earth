//! The five house personas on the sample Gulf moment: scripted play at
//! seasons 10 and 20, then the harness with a recorded model reply and with
//! the fund refusing.
//!
//! `cargo run -p mandate-agents --example personas_demo`

use mandate_agents::budget::{ScriptedReason, Tier};
use mandate_agents::harness::{play_moment, play_scripted, MomentResult, Seat};
use mandate_agents::persona::Persona;
use mandate_agents::sample::{gulf_context, gulf_digest};
use mandate_types::services::HouseModel;
use mandate_types::{Error, Result};

struct Recorded;
impl HouseModel for Recorded {
    fn complete(&self, request: &str) -> Result<(String, u64)> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/replies");
        let file = if request.contains("\"call\":\"propose\"") {
            "propose_good.txt"
        } else {
            "respond_mixed.txt"
        };
        Ok((
            std::fs::read_to_string(format!("{dir}/{file}")).unwrap(),
            350,
        ))
    }
}

struct Broke;
impl HouseModel for Broke {
    fn complete(&self, _: &str) -> Result<(String, u64)> {
        Err(Error::Limit("daily cap reached".into()))
    }
}

fn show(r: &MomentResult) {
    if let Some(p) = &r.propose.policy {
        let w = p.weights;
        println!(
            "  weights invest={} link={} fortify={} found={} care={} military={}",
            w.invest, w.link, w.fortify, w.found, w.care, w.military
        );
        if !p.war.declare_war_on.is_empty() {
            println!(
                "  DECLARES WAR on {:?}, pushes {:?}",
                p.war.declare_war_on, p.war.push
            );
        }
    }
    for o in &r.propose.offers {
        println!("  offer to {}: {:?}", o.to.0, o.terms);
    }
    println!("  says: {}", r.propose.statement);
    for a in &r.respond.answers {
        println!(
            "  answers {}: accept={} {:?}",
            a.offer_id, a.accept, a.reply
        );
    }
    println!(
        "  source={:?} cost={} micro-dollars issues={}",
        r.source,
        r.cost_micros,
        r.issues.len()
    );
}

fn main() {
    let ctx = gulf_context();
    for season in [10, 20] {
        let mut d = gulf_digest();
        d.season = season;
        println!("== scripted personas as seat red, season {season} (no model call)");
        for p in Persona::ALL {
            println!("{} (leans {:?})", p.name(), p.leans());
            show(&play_scripted(p, &ctx, &d, ScriptedReason::FundEmpty));
        }
    }
    println!("== harness: Industrialist house seat on Haiku, recorded model replies");
    let mut seat = Seat::house(Persona::Industrialist, Tier::Haiku);
    show(&play_moment(
        &mut seat,
        &Recorded,
        &ctx,
        &gulf_digest(),
        1_000_000,
    ));
    println!("== harness: same seat, house proxy refuses (daily cap)");
    show(&play_moment(
        &mut seat,
        &Broke,
        &ctx,
        &gulf_digest(),
        1_000_000,
    ));
}
