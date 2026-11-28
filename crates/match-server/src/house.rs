//! House seats (spec §11): a persona played through the house proxy on a
//! cheap model, or scripted for free when the fund, the moment cap or the
//! proxy says no. A house seat never stalls a match.

use mandate_agents::budget::{Mode, ScriptedReason, Tier};
use mandate_agents::harness::{self, MomentResult, Seat};
use mandate_agents::moment::{MomentContext, ValidRespond};
use mandate_agents::persona::Persona;
use mandate_agents::prompt::{respond_prompt, Digest};
use mandate_agents::{scripted, validate_respond};
use mandate_house_proxy::{Bucket, HouseProxy};
use mandate_types::services::HouseModel;
use mandate_types::{Error, MatchId, SeatId};

/// Where house seats get their model calls.
pub trait House: Send + Sync {
    /// A model for one seat, or `None` to play scripted.
    fn model(
        &self,
        m: &MatchId,
        seat: &SeatId,
        persona: Persona,
    ) -> Option<Box<dyn HouseModel + Send>>;
    /// What the fund has left, in micro-dollars.
    fn fund_left(&self) -> u64;
}

/// Every house seat plays its scripted persona. No model calls, no cost.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScriptedHouse;

impl House for ScriptedHouse {
    fn model(&self, _: &MatchId, _: &SeatId, _: Persona) -> Option<Box<dyn HouseModel + Send>> {
        None
    }
    fn fund_left(&self) -> u64 {
        0
    }
}

/// House seats on the shared house proxy, paid from the house-seats bucket.
#[derive(Debug, Clone)]
pub struct ProxyHouse(pub HouseProxy);

impl House for ProxyHouse {
    fn model(&self, m: &MatchId, seat: &SeatId, p: Persona) -> Option<Box<dyn HouseModel + Send>> {
        let model = self
            .0
            .for_seat(m.clone(), seat.clone(), Bucket::HouseSeats, p.key());
        Some(Box::new(model))
    }
    fn fund_left(&self) -> u64 {
        self.0.ledger().fund_remaining()
    }
}

/// A fresh house seat for a persona on the house tier.
pub fn seat(p: Persona) -> Seat {
    Seat::house(p, Tier::Haiku)
}

/// Play the propose call. Offers are answered in the respond round, so none
/// are shown here.
pub fn propose(
    s: &mut Seat,
    model: Option<&dyn HouseModel>,
    ctx: &MomentContext,
    d: &Digest,
    fund_left: u64,
) -> MomentResult {
    let ctx = MomentContext {
        offers_to_me: vec![],
        ..ctx.clone()
    };
    match model {
        Some(m) => harness::play_moment(s, m, &ctx, d, fund_left),
        None => harness::play_scripted(s.fallback, &ctx, d, ScriptedReason::FundEmpty),
    }
}

/// Answer the offers in `ctx`. Scripted when there is no model or no money;
/// a failed or refused call declines everything. Spend is added to the seat.
pub fn respond(
    s: &mut Seat,
    model: Option<&dyn HouseModel>,
    ctx: &MomentContext,
    d: &Digest,
    fund_left: u64,
) -> ValidRespond {
    let scripted = || {
        let r = serde_json::to_string(&scripted::respond(s.fallback, ctx, d)).expect("serialises");
        validate_respond(&r, ctx).0
    };
    let (Some(m), Mode::Model(_)) = (model, s.budget.plan(fund_left)) else {
        return scripted();
    };
    let Some(p) = respond_prompt(&s.brief, ctx, d) else {
        return ValidRespond::default();
    };
    match m.complete(&harness::encode_request(&p)) {
        Ok((text, cost)) => {
            s.budget.spent_micros += cost;
            validate_respond(&text, ctx).0
        }
        Err(Error::Limit(_)) => scripted(),
        Err(_) => validate_respond("", ctx).0,
    }
}
