//! Walk the sample replies in `tests/replies/` through validation and fencing.
//!
//! `cargo run -p mandate-agents --example moment_demo`

use mandate_agents::moment::MAX_STATEMENT_CHARS;
use mandate_agents::sample::gulf_context;
use mandate_agents::tools::{answer_offers_tool, submit_moment_tool};
use mandate_agents::{fence, validate_propose, validate_respond};

fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/replies");
    let ctx = gulf_context();
    println!("== tools offered to the model");
    for t in [submit_moment_tool(), answer_offers_tool()] {
        println!(
            "{}: {}",
            t["name"].as_str().unwrap(),
            t["description"].as_str().unwrap()
        );
    }
    for name in ["propose_good.txt", "propose_war.txt", "propose_hostile.txt"] {
        let text = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
        let (v, issues) = validate_propose(&text, &ctx);
        println!("\n== {name}  (seat red, moment {})", ctx.moment_id);
        match &v.policy {
            Some(p) => println!(
                "policy: weights permille {:?}, reserve {}, war {:?}",
                p.weights.as_array(),
                p.reserve_permille,
                p.war
            ),
            None => println!("policy: rejected, previous policy kept"),
        }
        for o in &v.offers {
            println!("offer to {}: {:?}", o.to.0, o.terms);
        }
        println!(
            "as rivals see it: {}",
            fence("rival:red", &v.statement, MAX_STATEMENT_CHARS)
        );
        for i in &issues {
            println!("  dropped  {i}");
        }
    }
    let text = std::fs::read_to_string(format!("{dir}/respond_mixed.txt")).unwrap();
    let (v, issues) = validate_respond(&text, &ctx);
    println!("\n== respond_mixed.txt");
    for a in &v.answers {
        println!(
            "answer {}: accept={} reply={:?}",
            a.offer_id, a.accept, a.reply
        );
    }
    for i in &issues {
        println!("  dropped  {i}");
    }
}
