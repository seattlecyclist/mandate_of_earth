//! Token budget and cost estimates for AI moments (spec §12 and §16).
//!
//! Prices are the published per-token rates the spec's cost model uses (as of
//! 3 Nov 2026), held in micro-dollars per million tokens so all maths is
//! integer. The house proxy keeps the real ledger and the fund; this module
//! sizes prompts to fit, estimates what a call will cost before it is made,
//! and enforces the per-seat moment cap.

use serde::{Deserialize, Serialize};

/// Most AI moments one seat may have in a match, extra moments included.
pub const MAX_MOMENTS_PER_SEAT: u32 = 8;

/// Retry allowance added to every estimate, in percent.
pub const RETRY_ALLOWANCE_PCT: u64 = 10;

/// Rough token count for budgeting: one token per three characters, rounded
/// up. Deliberately pessimistic for English and JSON, so caps hold.
pub fn estimate_tokens(text: &str) -> u32 {
    let chars = text.chars().count() as u32;
    chars.div_ceil(3)
}

/// The model tier a seat runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// House seats.
    Haiku,
    /// Featured headliners.
    Sonnet,
    /// Reference and testing only.
    Opus,
}

/// Prices in micro-dollars per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rates {
    /// Fresh input.
    pub input: u64,
    /// Cached input read.
    pub cache_read: u64,
    /// Output, thinking included.
    pub output: u64,
}

impl Tier {
    /// Published rates (spec §16). Haiku's cache-read rate is the spec's assumption.
    pub const fn rates(self) -> Rates {
        match self {
            Tier::Haiku => Rates {
                input: 100_000,
                cache_read: 10_000,
                output: 500_000,
            },
            Tier::Sonnet => Rates {
                input: 2_000_000,
                cache_read: 100_000,
                output: 10_000_000,
            },
            Tier::Opus => Rates {
                input: 4_000_000,
                cache_read: 200_000,
                output: 20_000_000,
            },
        }
    }
}

/// Which of the two moment calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Call {
    /// Policy, offers, statement.
    Propose,
    /// Answers to offers.
    Respond,
}

/// Token caps for one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallBudget {
    /// Stable, cacheable prefix (rules and brief).
    pub cached_in: u32,
    /// Fresh per-moment input (the digest).
    pub fresh_in: u32,
    /// Output cap passed as `max_tokens`.
    pub output: u32,
}

impl Call {
    /// Spec §12 sizes.
    pub const fn budget(self) -> CallBudget {
        match self {
            Call::Propose => CallBudget {
                cached_in: 1_500,
                fresh_in: 2_500,
                output: 1_000,
            },
            Call::Respond => CallBudget {
                cached_in: 1_000,
                fresh_in: 500,
                output: 300,
            },
        }
    }
}

/// Tokens actually used (or planned) for one call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Cached input tokens read.
    pub cached_in: u32,
    /// Fresh input tokens.
    pub fresh_in: u32,
    /// Output tokens.
    pub output: u32,
}

impl From<CallBudget> for Usage {
    fn from(b: CallBudget) -> Self {
        Usage {
            cached_in: b.cached_in,
            fresh_in: b.fresh_in,
            output: b.output,
        }
    }
}

/// Cost of `usage` on `tier` in micro-dollars, rounded up, without the retry
/// allowance.
pub fn cost_micros(tier: Tier, usage: Usage) -> u64 {
    let r = tier.rates();
    let nano = u64::from(usage.cached_in) * r.cache_read
        + u64::from(usage.fresh_in) * r.input
        + u64::from(usage.output) * r.output;
    nano.div_ceil(1_000_000)
}

/// Worst-case cost of one whole moment (propose and respond at their caps)
/// in micro-dollars, with the retry allowance. This is what a seat reserves
/// before its calls are made.
pub fn moment_reserve_micros(tier: Tier) -> u64 {
    let raw = cost_micros(tier, Call::Propose.budget().into())
        + cost_micros(tier, Call::Respond.budget().into());
    (raw * (100 + RETRY_ALLOWANCE_PCT)).div_ceil(100)
}

/// Why a seat plays a moment without a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptedReason {
    /// The seat used all [`MAX_MOMENTS_PER_SEAT`] moments.
    MomentCap,
    /// The fund (or this bucket) can't cover the moment.
    FundEmpty,
}

/// How a seat plays a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Call the model; the amount is the reservation in micro-dollars.
    Model(u64),
    /// Play the scripted persona with no model call.
    Scripted(ScriptedReason),
}

/// Per-seat spend tracking within one match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatBudget {
    /// Tier the seat runs on.
    pub tier: Tier,
    /// AI moments already played with a model.
    pub moments_used: u32,
    /// Micro-dollars actually spent.
    pub spent_micros: u64,
}

impl SeatBudget {
    /// A fresh seat on `tier`.
    pub fn new(tier: Tier) -> Self {
        SeatBudget {
            tier,
            moments_used: 0,
            spent_micros: 0,
        }
    }

    /// Decide how the next moment is played, given what the fund has left
    /// (as reported by the house proxy). Pure: call [`Self::record`] after.
    pub fn plan(&self, fund_left_micros: u64) -> Mode {
        let need = moment_reserve_micros(self.tier);
        if self.moments_used >= MAX_MOMENTS_PER_SEAT {
            Mode::Scripted(ScriptedReason::MomentCap)
        } else if fund_left_micros < need {
            Mode::Scripted(ScriptedReason::FundEmpty)
        } else {
            Mode::Model(need)
        }
    }

    /// Record a moment played with a model and what it really cost.
    pub fn record(&mut self, cost_micros: u64) {
        self.moments_used += 1;
        self.spent_micros += cost_micros;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spec §16 table: Haiku propose $0.00076, respond $0.00021,
    /// per moment $0.0011, per seat-match (6 moments) $0.0064.
    #[test]
    fn matches_spec_cost_table() {
        assert_eq!(cost_micros(Tier::Haiku, Call::Propose.budget().into()), 765);
        assert_eq!(cost_micros(Tier::Haiku, Call::Respond.budget().into()), 210);
        assert_eq!(moment_reserve_micros(Tier::Haiku), 1_073);
        assert_eq!(moment_reserve_micros(Tier::Haiku) * 6 / 100, 64);
        // Sonnet: propose $0.0152 before retries.
        assert_eq!(
            cost_micros(Tier::Sonnet, Call::Propose.budget().into()),
            15_150
        );
    }

    #[test]
    fn seat_switches_to_scripted() {
        let mut s = SeatBudget::new(Tier::Haiku);
        assert_eq!(s.plan(10), Mode::Scripted(ScriptedReason::FundEmpty));
        for _ in 0..MAX_MOMENTS_PER_SEAT {
            assert!(matches!(s.plan(1_000_000), Mode::Model(1_073)));
            s.record(900);
        }
        assert_eq!(s.plan(1_000_000), Mode::Scripted(ScriptedReason::MomentCap));
        assert_eq!(s.spent_micros, 7_200);
    }

    #[test]
    fn token_estimate_rounds_up() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 2);
        assert_eq!(estimate_tokens("ééé"), 1);
    }
}
