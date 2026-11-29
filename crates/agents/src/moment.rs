//! What an agent sees and returns at an AI moment.
//!
//! A moment has two structured calls per seat (spec §9 and §12):
//! **propose** returns a [`ProposeOutput`] (new policy, war plan, up to two
//! offers, a public statement) and **respond** returns a [`RespondOutput`]
//! (accept or decline each offer addressed to the seat).
//!
//! The `*Output` types are what a model writes: plain JSON with fractions as
//! floats. They are never handed to the engine directly. [`crate::validate`]
//! checks them against a [`MomentContext`] and turns them into the `Valid*`
//! types, which use whole permille so the engine stays fixed-point.

use std::collections::{BTreeMap, BTreeSet};

use mandate_types::{SeatId, TerritoryId};
use serde::{Deserialize, Serialize};

/// Most offers one seat may make in one propose call.
pub const MAX_OFFERS: usize = 2;
/// Longest public statement, in characters.
pub const MAX_STATEMENT_CHARS: usize = 280;
/// Longest private reply to an offer, in characters.
pub const MAX_REPLY_CHARS: usize = 140;
/// Longest logged reason, in characters. Shown in replays, never to rivals live.
pub const MAX_REASON_CHARS: usize = 400;
/// Most target regions in a policy.
pub const MAX_TARGETS: usize = 5;
/// Most entries in each war-plan list.
pub const MAX_WAR_ENTRIES: usize = 3;
/// Most sectors a policy may focus on.
pub const MAX_SECTORS: usize = 2;
/// Most hazards a policy may fortify against.
pub const MAX_HAZARDS: usize = 3;
/// Largest reserve, as a fraction of treasury.
pub const MAX_RESERVE: f64 = 0.5;

/// Everything the validator needs to know about the seat's situation.
///
/// The match server builds this from engine state when a moment opens. All
/// collections are ordered so validation is deterministic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MomentContext {
    /// Stable moment id, such as `m3`.
    pub moment_id: String,
    /// The seat being asked.
    pub me: SeatId,
    /// Every other seat still in the match.
    pub rivals: BTreeSet<SeatId>,
    /// Rivals this seat is currently at war with.
    pub at_war_with: BTreeSet<SeatId>,
    /// Every region on the map and who holds it.
    pub regions: BTreeMap<TerritoryId, Option<SeatId>>,
    /// Sector names the engine knows, such as `energy` or `know`.
    pub sectors: BTreeSet<String>,
    /// Hazard names the engine knows, such as `storm` or `flood`.
    pub hazards: BTreeSet<String>,
    /// Fund project types the engine knows, such as `link`.
    pub project_types: BTreeSet<String>,
    /// Offers addressed to this seat that need an answer this moment.
    pub offers_to_me: Vec<IncomingOffer>,
    /// Rivals this seat currently embargoes.
    #[serde(default)]
    pub embargoing: BTreeSet<SeatId>,
}

impl MomentContext {
    /// Who holds `region`, or `None` if it is unheld or unknown.
    pub fn holder(&self, region: &TerritoryId) -> Option<&SeatId> {
        self.regions.get(region).and_then(Option::as_ref)
    }

    /// True when this seat holds `region`.
    pub fn holds(&self, region: &TerritoryId) -> bool {
        self.holder(region) == Some(&self.me)
    }
}

/// An offer from a rival, waiting for this seat's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncomingOffer {
    /// Server-assigned id, such as `m3-red-1`.
    pub id: String,
    /// Who made it.
    pub from: SeatId,
    /// The validated terms.
    pub terms: ValidOffer,
}

// ---------------------------------------------------------------------------
// Model output, as written
// ---------------------------------------------------------------------------

/// Relative weights over the six things a bloc spends action points on.
/// They need not sum to 1; validation normalises them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    /// Invest in a sector in a region.
    #[serde(default)]
    pub invest: f64,
    /// Build links between regions.
    #[serde(default)]
    pub link: f64,
    /// Fortify against hazards.
    #[serde(default)]
    pub fortify: f64,
    /// Found new hubs.
    #[serde(default)]
    pub found: f64,
    /// Spend on wellbeing.
    #[serde(default)]
    pub care: f64,
    /// Carry out the war plan: raise, march, assault, garrison.
    #[serde(default)]
    pub military: f64,
}

/// How the bloc bids for fund grants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BidStyle {
    /// Bid where the need is greatest.
    Need,
    /// Bid where the return is highest.
    Merit,
    /// Don't bid.
    None,
}

/// Fund bid strategy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FundBid {
    /// Bidding style.
    pub style: BidStyle,
    /// Project type to bid on, from [`MomentContext::project_types`].
    #[serde(default)]
    pub project: Option<String>,
}

/// One war order: push from a held region toward an objective, optionally
/// through waypoints taken in turn (`from -> via[0] -> ... -> to`). The engine
/// keeps the order going between moments: when a step falls it moves on to the
/// next, and a step off the frontier is reached by the shortest road through
/// enemy land. The old `{from, to}` form is the same order with no waypoints.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Push {
    /// Region the forces start from; must be held by this seat.
    pub from: TerritoryId,
    /// The objective: the region to march on or assault last. Need not border your land.
    pub to: TerritoryId,
    /// Regions to take on the way, in order (at most [`MAX_PUSH_VIA`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<TerritoryId>,
}

impl Push {
    /// The regions to take, in order: the waypoints, then the objective.
    pub fn chain(&self) -> Vec<String> {
        self.via
            .iter()
            .chain([&self.to])
            .map(|r| r.0.clone())
            .collect()
    }
}

/// Most waypoints in one push.
pub const MAX_PUSH_VIA: usize = 4;

/// What the executor does with the military weight between moments.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarPlan {
    /// Rivals to declare war on now. War can only be declared at a moment.
    #[serde(default)]
    pub declare_war_on: Vec<SeatId>,
    /// Held regions to raise forces in.
    #[serde(default)]
    pub raise: Vec<TerritoryId>,
    /// Fronts to push.
    #[serde(default)]
    pub push: Vec<Push>,
    /// Held regions to garrison and hold.
    #[serde(default)]
    pub hold: Vec<TerritoryId>,
    /// Rivals to start an embargo on now: trade income between you stops until you lift it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embargo: Vec<SeatId>,
    /// Rivals whose embargo you lift now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lift_embargo: Vec<SeatId>,
    /// Rivals to lobby for their Assembly vote now: your banked influence is split
    /// evenly between them (only before the vote).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lobby: Vec<SeatId>,
}

/// The policy the deterministic executor follows until the next moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Action weights.
    pub weights: Weights,
    /// Sectors to favour when investing.
    #[serde(default)]
    pub sector_focus: Vec<String>,
    /// Regions to favour for any action.
    #[serde(default)]
    pub targets: Vec<TerritoryId>,
    /// Hazards to fortify against.
    #[serde(default)]
    pub fortify_hazards: Vec<String>,
    /// Share of treasury to keep in reserve, 0 to 0.5.
    #[serde(default)]
    pub reserve: f64,
    /// Fund bid strategy.
    #[serde(default)]
    pub fund_bid: Option<FundBid>,
    /// War plan.
    #[serde(default)]
    pub war: WarPlan,
}

/// When an aid transfer is paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AidWhen {
    /// Paid at once.
    Now,
    /// Paid automatically after the recipient's next shock.
    AfterShock,
}

/// Which way a tribute flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TributeDirection {
    /// The proposer pays the recipient.
    Pay,
    /// The proposer asks the recipient to pay.
    Demand,
}

/// Terms of an offer. Agents choose among these types only; they can't invent
/// numbers or rules beyond the ranges here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum OfferTerms {
    /// Build a shared link between a region of each bloc, splitting the cost.
    CorridorPact {
        /// Region held by the proposer.
        a: TerritoryId,
        /// Region held by the recipient.
        b: TerritoryId,
        /// Proposer's share of the cost, 0.3 to 0.7.
        split: f64,
    },
    /// Bid jointly on a project type for 2 to 10 seasons.
    FundCoalition {
        /// Project type.
        project: String,
        /// Length in seasons.
        seasons: u32,
    },
    /// Neither bloc draws the other's residents at the border, 1 to 10 seasons.
    BorderTruce {
        /// Length in seasons.
        seasons: u32,
    },
    /// One-off payment of up to 10% of the proposer's treasury.
    AidTransfer {
        /// Share of treasury, above 0 and at most 0.1.
        share: f64,
        /// When it is paid.
        when: AidWhen,
    },
    /// Join a war on the recipient's side against a third seat.
    Alliance {
        /// The common enemy.
        against: SeatId,
    },
    /// Stop fighting for 1 to 10 seasons. Only between seats at war.
    Ceasefire {
        /// Length in seasons.
        seasons: u32,
    },
    /// End a war, optionally trading one region. Only between seats at war.
    Peace {
        /// A region the proposer gives up.
        #[serde(default)]
        cede: Option<TerritoryId>,
        /// A region the proposer asks for.
        #[serde(default)]
        demand: Option<TerritoryId>,
    },
    /// A share of treasury each season for 1 to 10 seasons.
    Tribute {
        /// Share of treasury per season, above 0 and at most 0.1.
        share: f64,
        /// Length in seasons.
        seasons: u32,
        /// Who pays.
        direction: TributeDirection,
    },
    /// For 2 to 10 seasons, a war declared on either seat drags the other in against the attacker.
    DefensePact {
        /// Length in seasons.
        seasons: u32,
    },
    /// End a war on terms: regions each side gives up, and reparations. Only between seats at war.
    PeaceTreaty {
        /// Up to three of the proposer's regions to give up.
        #[serde(default)]
        cede: Vec<TerritoryId>,
        /// Up to three of the recipient's regions to ask for (never its capital).
        #[serde(default)]
        demand: Vec<TerritoryId>,
        /// Reparations: share of the payer's income each season, 0 to 0.1.
        #[serde(default)]
        reparations: f64,
        /// Seasons of reparations, 1 to 10 (ignored without reparations).
        #[serde(default)]
        seasons: u32,
        /// Who pays reparations.
        #[serde(default = "demand")]
        direction: TributeDirection,
    },
    /// Ask the recipient to join your embargo on a third seat.
    Embargo {
        /// The seat to embargo.
        against: SeatId,
    },
}

fn demand() -> TributeDirection {
    TributeDirection::Demand
}

impl OfferTerms {
    /// Every offer type name, as it appears in JSON. Tool schemas list these.
    pub const TYPES: [&'static str; 11] = [
        "corridor_pact",
        "fund_coalition",
        "border_truce",
        "aid_transfer",
        "alliance",
        "ceasefire",
        "peace",
        "tribute",
        "defense_pact",
        "peace_treaty",
        "embargo",
    ];
}

/// An offer as the model writes it: a recipient plus terms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OfferOut {
    /// Recipient seat.
    pub to: SeatId,
    /// Terms.
    #[serde(flatten)]
    pub terms: OfferTerms,
}

/// The propose call's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposeOutput {
    /// New policy.
    pub policy: Policy,
    /// Up to two offers.
    #[serde(default)]
    pub offers: Vec<OfferOut>,
    /// Public statement, up to 280 characters.
    #[serde(default)]
    pub statement: String,
    /// Private reasoning for the replay, up to 400 characters.
    #[serde(default)]
    pub reason: String,
}

/// One answer to an offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// Id of the offer being answered.
    pub offer_id: String,
    /// Accept or decline.
    pub accept: bool,
    /// Optional private reply, up to 140 characters.
    #[serde(default)]
    pub reply: String,
}

/// The respond call's output.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RespondOutput {
    /// Answers, at most one per offer.
    #[serde(default)]
    pub answers: Vec<Answer>,
}

// ---------------------------------------------------------------------------
// Validated, fixed-point forms handed to the engine
// ---------------------------------------------------------------------------

/// Action weights in permille, summing to exactly 1000.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ValidWeights {
    /// Invest.
    pub invest: u16,
    /// Link.
    pub link: u16,
    /// Fortify.
    pub fortify: u16,
    /// Found.
    pub found: u16,
    /// Care.
    pub care: u16,
    /// Military.
    pub military: u16,
}

impl ValidWeights {
    /// Weights as an array in field order.
    pub fn as_array(&self) -> [u16; 6] {
        [
            self.invest,
            self.link,
            self.fortify,
            self.found,
            self.care,
            self.military,
        ]
    }
}

/// A policy that passed validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidPolicy {
    /// Weights in permille.
    pub weights: ValidWeights,
    /// Known sectors, deduplicated, in the order given.
    pub sector_focus: Vec<String>,
    /// Known regions, deduplicated, in the order given.
    pub targets: Vec<TerritoryId>,
    /// Known hazards, deduplicated, in the order given.
    pub fortify_hazards: Vec<String>,
    /// Reserve in permille of treasury, 0 to 500.
    pub reserve_permille: u16,
    /// Fund bid; `None` means don't bid.
    pub fund_bid: Option<FundBid>,
    /// War plan with only legal entries.
    pub war: WarPlan,
}

/// Offer terms that passed validation, with fractions in permille.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ValidOffer {
    /// See [`OfferTerms::CorridorPact`].
    CorridorPact {
        /// Proposer's region.
        a: TerritoryId,
        /// Recipient's region.
        b: TerritoryId,
        /// Proposer's cost share, 300 to 700.
        split_permille: u16,
    },
    /// See [`OfferTerms::FundCoalition`].
    FundCoalition {
        /// Project type.
        project: String,
        /// Seasons, 2 to 10.
        seasons: u32,
    },
    /// See [`OfferTerms::BorderTruce`].
    BorderTruce {
        /// Seasons, 1 to 10.
        seasons: u32,
    },
    /// See [`OfferTerms::AidTransfer`].
    AidTransfer {
        /// Share of treasury, 1 to 100.
        share_permille: u16,
        /// When it is paid.
        when: AidWhen,
    },
    /// See [`OfferTerms::Alliance`].
    Alliance {
        /// Common enemy.
        against: SeatId,
    },
    /// See [`OfferTerms::Ceasefire`].
    Ceasefire {
        /// Seasons, 1 to 10.
        seasons: u32,
    },
    /// See [`OfferTerms::Peace`].
    Peace {
        /// Region the proposer gives up.
        cede: Option<TerritoryId>,
        /// Region the proposer asks for.
        demand: Option<TerritoryId>,
    },
    /// See [`OfferTerms::Tribute`].
    Tribute {
        /// Share per season, 1 to 100.
        share_permille: u16,
        /// Seasons, 1 to 10.
        seasons: u32,
        /// Who pays.
        direction: TributeDirection,
    },
    /// See [`OfferTerms::DefensePact`].
    DefensePact {
        /// Seasons, 2 to 10.
        seasons: u32,
    },
    /// See [`OfferTerms::PeaceTreaty`].
    PeaceTreaty {
        /// Proposer's regions it gives up.
        cede: Vec<TerritoryId>,
        /// Recipient's regions it is asked for.
        demand: Vec<TerritoryId>,
        /// Reparations per season, 0 to 100.
        reparations_permille: u16,
        /// Seasons of reparations, 0 when there are none.
        seasons: u32,
        /// Who pays reparations.
        direction: TributeDirection,
    },
    /// See [`OfferTerms::Embargo`].
    Embargo {
        /// The seat to embargo.
        against: SeatId,
    },
}

/// An offer that passed validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidOfferOut {
    /// Recipient.
    pub to: SeatId,
    /// Terms.
    pub terms: ValidOffer,
}

/// A propose output that passed validation, ready for the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidPropose {
    /// New policy, or `None` to keep the previous one.
    pub policy: Option<ValidPolicy>,
    /// Legal offers.
    pub offers: Vec<ValidOfferOut>,
    /// Cleaned statement; may be empty.
    pub statement: String,
    /// Cleaned reason; may be empty.
    pub reason: String,
}

/// A respond output that passed validation: exactly one answer per incoming
/// offer, in the order the offers were presented. Missing answers decline.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ValidRespond {
    /// One answer per offer in [`MomentContext::offers_to_me`].
    pub answers: Vec<Answer>,
}
