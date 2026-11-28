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
    /// Forces raised per √(million residents), before the Making bonus.
    pub raise_forces: Fx,
    /// Cost of `raise()` as a share of the region's output.
    pub raise_cost: Fx,
    /// Upkeep per unit of force per season, as a share of the bloc's mean region output.
    pub upkeep: Fx,
    /// Cost of `garrison()` as a share of the region's output.
    pub garrison_cost: Fx,
    /// Attack must exceed this multiple of defence (times the 0.9 to 1.1 roll).
    pub assault_margin: Fx,
    /// Combat bonus per Frontier stage.
    pub tech_bonus: Fx,
    /// Defence bonus per garrison level.
    pub garrison_bonus: Fx,
    /// Defence multiplier in a bloc's capital.
    pub capital_defence: Fx,
    /// Militia per √(million residents) defending a region with no forces.
    pub militia: Fx,
    /// Share of each side's forces lost, scaled by the other side's relative strength.
    pub combat_losses: Fx,
    /// Wellbeing lost by a conquered region.
    pub conquest_wellbeing: Fx,
    /// Share of a conquered region's residents who flee to the old owner's neighbours.
    pub conquest_flee: Fx,
    /// Seasons of unrest after a conquest.
    pub unrest_seasons: u8,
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
            raise_forces: Fx::ONE,
            raise_cost: Fx::ratio(1, 100),
            upkeep: Fx::ratio(5, 1000),
            garrison_cost: Fx::ratio(3, 1000),
            assault_margin: Fx::ratio(12, 10),
            tech_bonus: Fx::ratio(1, 10),
            garrison_bonus: Fx::ratio(2, 10),
            capital_defence: Fx::int(2),
            militia: Fx::ONE,
            combat_losses: Fx::ratio(1, 2),
            conquest_wellbeing: Fx::int(10),
            conquest_flee: Fx::ratio(1, 10),
            unrest_seasons: 4,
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
