//! Every balance constant in one place (spec §7: "All constants live in tuning.json").
//! The balance workstream edits these as JSON; the hash goes into each log so a
//! replay refuses to run under different constants.

use crate::fixed::Fx;
use crate::hash::StateHasher;
use mandate_types::HAZARDS;

/// Balance constants, in fixed point. Serializes as raw fixed-point integers
/// (value × 2^20) so JSON round-trips exactly.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// Seasons per match.
    pub seasons: u32,
    /// Tax rate τ: share of output into the treasury each season.
    pub tax: Fx,
    /// Treasury cap, in seasons of income (current plus two carried over).
    pub treasury_cap_seasons: Fx,
    /// Output growth per unit of capital, scaled by `LQ^0.5` (β).
    pub capital_return: Fx,
    /// Share of capital that finishes paying back each season.
    pub capital_decay: Fx,
    /// Growth from a relative gain in access (λ).
    pub access_gain: Fx,
    /// Severity of each hazard as a share of output.
    pub severity: [Fx; HAZARDS],
    /// Loss reduction per resilience point.
    pub resilience_cut: Fx,
    /// Resilience decay per season down to 1.
    pub resilience_decay: Fx,
    /// Wellbeing per unit of relative change in output per head (a).
    pub wb_income: Fx,
    /// Wellbeing lost per unit of shock loss share (b).
    pub wb_loss: Fx,
    /// Wellbeing drift per unit of sector diversity above `wb_diversity_mid` (c).
    pub wb_diversity: Fx,
    /// Diversity at which the drift is zero.
    pub wb_diversity_mid: Fx,
    /// Migration rate m.
    pub migration: Fx,
    /// Wellbeing added by `care()`.
    pub care_wb: Fx,
    /// Extra pull on neighbours' residents from `care()` at a border.
    pub care_pull: Fx,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            seasons: 40,
            tax: Fx::ratio(8, 100),
            treasury_cap_seasons: Fx::int(3),
            capital_return: Fx::ratio(1, 100),
            capital_decay: Fx::ratio(10, 100),
            access_gain: Fx::ratio(20, 100),
            severity: [
                Fx::ratio(8, 100),
                Fx::ratio(6, 100),
                Fx::ratio(12, 100),
                Fx::ratio(4, 100),
                Fx::ratio(5, 100),
            ],
            resilience_cut: Fx::ratio(15, 100),
            resilience_decay: Fx::ratio(1, 10),
            wb_income: Fx::int(50),
            wb_loss: Fx::int(50),
            wb_diversity: Fx::ONE,
            wb_diversity_mid: Fx::ratio(6, 10),
            migration: Fx::ratio(4, 1000),
            care_wb: Fx::int(3),
            care_pull: Fx::int(5),
        }
    }
}

impl Tuning {
    /// Hash of every constant, recorded in the match log.
    pub fn hash(&self) -> u64 {
        let mut h = StateHasher::default();
        // serde_json of integers is canonical for this struct (fixed field order).
        h.bytes(serde_json::to_string(self).unwrap_or_default().as_bytes());
        h.finish()
    }
}
