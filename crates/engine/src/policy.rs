//! The policy an agent hands the executor at a moment (spec §4), in two forms:
//! [`PolicyInput`], the untrusted JSON a model writes, and [`Policy`], the
//! validated fixed-point form the engine logs and plays.

use crate::fixed::Fx;
use crate::map::Map;
use mandate_types::{Hazard, Sector};

/// Executor action families, in the index order of [`Policy::weights`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    /// `invest(region, sector)`.
    Invest = 0,
    /// `link(a, b)`.
    Link = 1,
    /// `fortify(region, hazard)`.
    Fortify = 2,
    /// `found(region, hub)`.
    Found = 3,
    /// `care(region)`.
    Care = 4,
    /// `raise`, `march`, `assault`, `garrison`.
    Military = 5,
}

/// Number of action families.
pub const KINDS: usize = 6;

/// How a bloc bids in the fund round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BidStyle {
    /// Argue need: scores higher when output per head is low.
    #[default]
    Need,
    /// Argue return: scores higher when the bloc's specialization is strong.
    Return,
}

/// Untrusted policy JSON from a model. Every field is optional; unknown fields are ignored.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PolicyInput {
    /// Weights by action family name (`invest`, `link`, `fortify`, `found`, `care`, `military`).
    pub weights: std::collections::BTreeMap<String, f64>,
    /// Up to two sectors to invest in.
    pub sector_focus: Vec<Sector>,
    /// Up to four own regions to develop first.
    pub targets: Vec<String>,
    /// Up to three hazards to fortify against.
    pub fortify_hazards: Vec<Hazard>,
    /// Share of treasury to keep, 0 to 0.5.
    pub reserve: f64,
    /// Fund round bid.
    pub fund_bid: BidStyle,
    /// Up to four enemy regions to attack, in priority order.
    pub fronts: Vec<String>,
    /// Up to four own regions to garrison.
    pub hold: Vec<String>,
    /// Up to four war orders, in priority order. Each is a chain of regions to
    /// take in turn; the last is the order's objective. A step that is not on
    /// the frontier is reached along the shortest path through enemy land.
    pub orders: Vec<Vec<String>>,
}

/// Validated policy. This is what the log records.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Policy {
    /// Weights per [`ActionKind`], summing to one.
    pub weights: [Fx; KINDS],
    /// Sectors to invest in (at most 2).
    pub sector_focus: Vec<Sector>,
    /// Regions to develop (at most 4).
    pub targets: Vec<u16>,
    /// Hazards to fortify against (at most 3).
    pub fortify_hazards: Vec<Hazard>,
    /// Treasury share kept back.
    pub reserve: Fx,
    /// Fund bid style.
    pub fund_bid: BidStyle,
    /// Enemy regions to attack (at most 4).
    pub fronts: Vec<u16>,
    /// Regions to garrison (at most 4).
    pub hold: Vec<u16>,
    /// War orders (at most [`MAX_ORDERS`], each at most [`MAX_ORDER_STEPS`] regions):
    /// chains of regions to take in turn, the last being the objective. Absent in
    /// logs recorded before orders existed, and then left out again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<Vec<u16>>,
}

/// Most war orders in a policy.
pub const MAX_ORDERS: usize = 4;
/// Most regions in one war order's chain.
pub const MAX_ORDER_STEPS: usize = 6;

impl Default for Policy {
    /// A balanced peacetime policy, used before the first moment and for autopilot.
    fn default() -> Self {
        let w = |n| Fx::ratio(n, 100);
        Policy {
            weights: [w(40), w(15), w(20), w(5), w(15), w(5)],
            sector_focus: vec![],
            targets: vec![],
            fortify_hazards: vec![],
            reserve: w(15),
            fund_bid: BidStyle::Need,
            fronts: vec![],
            hold: vec![],
            orders: vec![],
        }
    }
}

impl Policy {
    /// Feed every field into a state hash.
    pub fn hash_into(&self, h: &mut crate::hash::StateHasher) {
        h.fxs(&self.weights);
        h.u64(self.sector_focus.len() as u64);
        self.sector_focus.iter().for_each(|s| h.u64(*s as u64));
        h.u64(self.fortify_hazards.len() as u64);
        self.fortify_hazards.iter().for_each(|z| h.u64(*z as u64));
        h.fx(self.reserve);
        h.u64(self.fund_bid as u64);
        for list in [&self.targets, &self.fronts, &self.hold] {
            h.u64(list.len() as u64);
            list.iter().for_each(|r| h.u64(*r as u64));
        }
        // Hashed only when present, so policies without orders hash as they always did.
        if !self.orders.is_empty() {
            h.u64(0x6f72_6465_7273); // "orders"
            h.u64(self.orders.len() as u64);
            for o in &self.orders {
                h.u64(o.len() as u64);
                o.iter().for_each(|r| h.u64(*r as u64));
            }
        }
    }

    /// The do-nothing policy used for baselines: every season is `hold()`.
    pub fn idle() -> Policy {
        Policy {
            weights: [Fx::ZERO; KINDS],
            reserve: Fx::ONE,
            ..Policy::default()
        }
    }

    /// True for the do-nothing policy.
    pub fn is_idle(&self) -> bool {
        self.weights.iter().all(|w| *w == Fx::ZERO)
    }

    /// Validate untrusted input. Never fails: bad parts are dropped or clamped,
    /// and all-zero weights mean `hold()` every season.
    pub fn from_input(input: &PolicyInput, map: &Map) -> Policy {
        const NAMES: [&str; KINDS] = ["invest", "link", "fortify", "found", "care", "military"];
        let mut raw = [Fx::ZERO; KINDS];
        for (k, name) in NAMES.iter().enumerate() {
            if let Some(v) = input.weights.get(*name) {
                raw[k] = Fx::from_f64(*v).clamp(Fx::ZERO, Fx::ONE);
            }
        }
        let total: Fx = raw.iter().copied().sum();
        let weights = if total.is_pos() {
            raw.map(|w| w / total)
        } else {
            [Fx::ZERO; KINDS]
        };
        let regions = |ids: &[String], max: usize| -> Vec<u16> {
            let mut out = Vec::new();
            for id in ids.iter().take(16) {
                if let Some(i) = map.find(id) {
                    if !out.contains(&i) && out.len() < max {
                        out.push(i);
                    }
                }
            }
            out
        };
        let mut sector_focus = input.sector_focus.clone();
        sector_focus.dedup();
        sector_focus.truncate(2);
        let mut fortify_hazards = input.fortify_hazards.clone();
        fortify_hazards.dedup();
        fortify_hazards.truncate(3);
        Policy {
            weights,
            sector_focus,
            targets: regions(&input.targets, 4),
            fortify_hazards,
            reserve: Fx::from_f64(input.reserve).clamp(Fx::ZERO, Fx::ratio(1, 2)),
            fund_bid: input.fund_bid,
            fronts: regions(&input.fronts, 4),
            hold: regions(&input.hold, 4),
            orders: input
                .orders
                .iter()
                .take(16)
                .map(|o| regions(o, MAX_ORDER_STEPS))
                .filter(|o| !o.is_empty())
                .take(MAX_ORDERS)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmap;

    #[test]
    fn hostile_input_is_clamped() {
        let map = Map::load(&testmap::grid(4, 4, 1)).unwrap();
        let input: PolicyInput = serde_json::from_str(
            r#"{"weights":{"invest":5,"care":-3,"military":0.5,"hack":9},
                "targets":["t-0-0","nope","t-0-0","t-1-0","t-2-0","t-3-0","t-0-1"],
                "reserve":7,"sector_focus":["know","know","energy","farming"]}"#,
        )
        .unwrap();
        let p = Policy::from_input(&input, &map);
        assert_eq!(p.weights[ActionKind::Care as usize], Fx::ZERO);
        assert!(p.weights.iter().copied().sum::<Fx>().0.abs_diff(Fx::ONE.0) <= 8);
        assert_eq!(p.targets.len(), 4);
        assert_eq!(p.reserve, Fx::ratio(1, 2));
        assert_eq!(p.sector_focus, vec![Sector::Know, Sector::Energy]);
        assert!(Policy::from_input(&PolicyInput::default(), &map).is_idle());
    }

    #[test]
    fn orders_parse_and_old_forms_still_do() {
        let map = Map::load(&testmap::grid(4, 4, 1)).unwrap();
        // Old agent input: single-hop fronts, no orders.
        let old: PolicyInput =
            serde_json::from_str(r#"{"weights":{"military":1},"fronts":["t-1-0"]}"#).unwrap();
        let p = Policy::from_input(&old, &map);
        assert_eq!(p.fronts, vec![1]);
        assert!(p.orders.is_empty());
        // A policy without orders serialises without the field, and an old log's policy
        // (no `orders` key) parses back to the same thing and hashes the same.
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains("orders"));
        let back: Policy = serde_json::from_str(&json).unwrap();
        assert_eq!(back, p);
        let hash = |p: &Policy| {
            let mut h = crate::hash::StateHasher::default();
            p.hash_into(&mut h);
            h.finish()
        };
        assert_eq!(hash(&back), hash(&p));
        // New input: chains and objectives; bad ids drop, empty chains drop.
        let new: PolicyInput = serde_json::from_str(
            r#"{"orders":[["t-1-0","nope","t-2-0","t-1-0"],["nope"],["t-3-3"]]}"#,
        )
        .unwrap();
        let q = Policy::from_input(&new, &map);
        let id = |s: &str| map.find(s).unwrap();
        assert_eq!(
            q.orders,
            vec![vec![id("t-1-0"), id("t-2-0")], vec![id("t-3-3")]]
        );
        assert_ne!(
            hash(&q),
            hash(&Policy::from_input(&PolicyInput::default(), &map))
        );
        let json = serde_json::to_string(&q).unwrap();
        assert_eq!(serde_json::from_str::<Policy>(&json).unwrap(), q);
    }
}
