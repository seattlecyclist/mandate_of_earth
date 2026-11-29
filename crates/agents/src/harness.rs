//! Plays one AI moment for one model-backed seat: house seats and website
//! starter seats. (Seats played over MCP by a player's own Claude submit
//! through the gateway and are validated with [`crate::validate`] directly.)
//!
//! The flow follows spec §12: check the seat's budget, build the propose
//! prompt, call the model through [`HouseModel`], validate; then the same for
//! respond if any offers need an answer. Whatever happens, the result is a
//! valid engine input:
//!
//! * over budget, at the moment cap, or refused by the house proxy: the
//!   seat's scripted persona plays the whole moment for free;
//! * a failed or timed-out call: the seat keeps its policy and declines
//!   every offer;
//! * a malformed reply: whatever is legal is kept.

use mandate_types::services::HouseModel;
use mandate_types::Error;
use serde::{Deserialize, Serialize};

use crate::budget::{Mode, ScriptedReason, SeatBudget};
use crate::moment::{MomentContext, ValidPropose, ValidRespond};
use crate::persona::Persona;
use crate::prompt::{propose_prompt, respond_prompt, Brief, Digest, Prompt};
use crate::scripted;
use crate::validate::{extract_json, validate_propose, validate_respond, Issue};

/// A model-backed seat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    /// The brief its prompts use.
    pub brief: Brief,
    /// Scripted persona used when no model call is made.
    pub fallback: Persona,
    /// Spend so far.
    pub budget: SeatBudget,
}

impl Seat {
    /// A house seat for `persona` on `tier`.
    pub fn house(persona: Persona, tier: crate::budget::Tier) -> Self {
        Seat {
            brief: persona.brief(),
            fallback: persona,
            budget: SeatBudget::new(tier),
        }
    }
}

/// Who decided the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The model answered.
    Model,
    /// The scripted persona played, for this reason.
    Scripted(ScriptedReason),
    /// The model call failed; previous policy kept, offers declined.
    Failed,
}

/// Everything one seat decided at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MomentResult {
    /// Validated propose output.
    pub propose: ValidPropose,
    /// Validated answers, one per incoming offer.
    pub respond: ValidRespond,
    /// What validation dropped, for the log and feedback.
    pub issues: Vec<String>,
    /// Who decided.
    pub source: Source,
    /// Micro-dollars spent.
    pub cost_micros: u64,
}

/// Encode a prompt as the request string passed to [`HouseModel::complete`]:
/// JSON with `call`, `system` (the cacheable prefix), `user`, `tool` (the one
/// tool to force) and `max_output`. The house proxy adds the model and key.
pub fn encode_request(p: &Prompt) -> String {
    serde_json::to_string(p).expect("prompt serialises")
}

/// The house proxy answers with a scripted placeholder when its ledger
/// refuses a call. Recognise it so the full scripted persona plays instead.
fn is_proxy_refusal(text: &str, cost: u64) -> bool {
    cost == 0
        && extract_json(text)
            .and_then(|j| serde_json::from_str::<serde_json::Value>(j).ok())
            .is_some_and(|v| v.get("scripted") == Some(&serde_json::Value::Bool(true)))
}

enum Reply {
    Text(String, u64),
    Refused,
    Failed,
}

fn call(model: &dyn HouseModel, p: &Prompt) -> Reply {
    match model.complete(&encode_request(p)) {
        Ok((text, cost)) if is_proxy_refusal(&text, cost) => Reply::Refused,
        Ok((text, cost)) => Reply::Text(text, cost),
        Err(Error::Limit(_)) => Reply::Refused,
        Err(_) => Reply::Failed,
    }
}

fn strings(issues: Vec<Issue>) -> Vec<String> {
    issues.into_iter().map(|i| i.to_string()).collect()
}

/// Play the moment with the seat's scripted persona. Free and deterministic.
pub fn play_scripted(
    persona: Persona,
    ctx: &MomentContext,
    d: &Digest,
    reason: ScriptedReason,
) -> MomentResult {
    let p = serde_json::to_string(&scripted::propose(persona, ctx, d)).expect("serialises");
    let r = serde_json::to_string(&scripted::respond(persona, ctx, d)).expect("serialises");
    let (propose, mut issues) = validate_propose(&p, ctx);
    let (respond, more) = validate_respond(&r, ctx);
    issues.extend(more);
    MomentResult {
        propose,
        respond,
        issues: strings(issues),
        source: Source::Scripted(reason),
        cost_micros: 0,
    }
}

/// Play one moment for `seat`. `fund_left_micros` is what the house proxy
/// reports for the paying bucket.
pub fn play_moment(
    seat: &mut Seat,
    model: &dyn HouseModel,
    ctx: &MomentContext,
    d: &Digest,
    fund_left_micros: u64,
) -> MomentResult {
    if let Mode::Scripted(reason) = seat.budget.plan(fund_left_micros) {
        return play_scripted(seat.fallback, ctx, d, reason);
    }

    let mut cost = 0;
    let mut issues = vec![];
    let mut source = Source::Model;
    let propose = match call(model, &propose_prompt(&seat.brief, ctx, d)) {
        Reply::Refused => {
            return play_scripted(seat.fallback, ctx, d, ScriptedReason::FundEmpty);
        }
        Reply::Failed => {
            source = Source::Failed;
            validate_propose("", ctx).0
        }
        Reply::Text(text, c) => {
            cost += c;
            let (mut v, i) = validate_propose(&text, ctx);
            issues.extend(strings(i));
            if v.statement.is_empty() {
                // A paid moment always speaks to the table: use the persona's own line.
                v.statement = scripted::propose(seat.fallback, ctx, d).statement;
                issues.push("statement: empty from the model, scripted line used".into());
            }
            v
        }
    };

    let respond = match respond_prompt(&seat.brief, ctx, d) {
        None => ValidRespond::default(),
        Some(p) => match call(model, &p) {
            Reply::Text(text, c) => {
                cost += c;
                let (v, i) = validate_respond(&text, ctx);
                issues.extend(strings(i));
                v
            }
            // Out of time or money mid-moment: decline everything.
            Reply::Refused | Reply::Failed => validate_respond("", ctx).0,
        },
    };

    seat.budget.record(cost);
    MomentResult {
        propose,
        respond,
        issues,
        source,
        cost_micros: cost,
    }
}
