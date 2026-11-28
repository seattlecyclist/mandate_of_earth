//! Render both prompts for seat Red on the sample Gulf moment, and show the
//! token budget and cost.
//!
//! `cargo run -p mandate-agents --example prompt_demo`

use mandate_agents::budget::{cost_micros, moment_reserve_micros, Call, SeatBudget, Tier, Usage};
use mandate_agents::prompt::{propose_prompt, respond_prompt, Brief};
use mandate_agents::sample::{gulf_context, gulf_digest};

fn main() {
    let brief = Brief::Player {
        civ: "Gulf Republic".into(),
        charter: "Build the Gulf corridor first. Go to war only to defend Houston.".into(),
        pledges: vec!["keep_every_pact".into()],
        risk: 2,
    };
    let ctx = gulf_context();
    let p = propose_prompt(&brief, &ctx, &gulf_digest());
    let (cached, fresh) = p.estimated_input();
    println!(
        "== propose: stable prefix (cached), {cached} tokens of {} allowed",
        Call::Propose.budget().cached_in
    );
    println!("{}", p.system);
    println!(
        "== propose: fresh digest, {fresh} tokens of {} allowed",
        Call::Propose.budget().fresh_in
    );
    println!("{}", p.user);
    let r = respond_prompt(&brief, &ctx, &gulf_digest()).expect("Blue made an offer");
    println!("\n== respond: fresh part, {} tokens", r.estimated_input().1);
    println!("{}", r.user);
    println!("\n== budget per seat (micro-dollars)");
    for tier in [Tier::Haiku, Tier::Sonnet, Tier::Opus] {
        let used = Usage {
            cached_in: cached,
            fresh_in: fresh,
            output: 600,
        };
        println!(
            "{tier:?}: this propose ~{} | worst-case moment reserve {} | 6 moments {}",
            cost_micros(tier, used),
            moment_reserve_micros(tier),
            moment_reserve_micros(tier) * 6
        );
    }
    let mut seat = SeatBudget::new(Tier::Haiku);
    for _ in 0..8 {
        seat.record(moment_reserve_micros(Tier::Haiku));
    }
    println!("Haiku seat after 8 moments: {:?}", seat.plan(5_000_000));
    println!(
        "Fresh Haiku seat, fund down to $0.001: {:?}",
        SeatBudget::new(Tier::Haiku).plan(1_000)
    );
}
