//! Match state, moments, offers and events. Skeleton: workstream A fills in detail additively.

use crate::ids::{MatchId, SeatId, TerritoryId};

/// One season of play; a match is 40 seasons.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct Season(pub u32);

/// Who controls a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SeatKind {
    /// A player's own agent connected over MCP.
    PlayerMcp,
    /// A house agent funded from the house fund.
    House,
    /// Scripted autopilot.
    Autopilot,
}

/// Public snapshot of a match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchState {
    /// Match id.
    pub id: MatchId,
    /// Current season.
    pub season: Season,
    /// Seats and who controls them.
    pub seats: Vec<(SeatId, SeatKind)>,
    /// Owner of each territory, if any.
    pub owners: Vec<(TerritoryId, Option<SeatId>)>,
}

/// Kinds of decision moment where an agent is consulted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MomentKind {
    /// Choose a strategic directive.
    Directive,
    /// Answer or make a diplomatic offer.
    Diplomacy,
    /// Decide a campaign.
    Campaign,
    /// Public statement.
    Statement,
}

/// A decision point presented to one seat, with a deadline in seconds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Moment {
    /// Match.
    pub match_id: MatchId,
    /// Seat being asked.
    pub seat: SeatId,
    /// Season the moment occurs in.
    pub season: Season,
    /// Kind of decision.
    pub kind: MomentKind,
    /// Seconds before autopilot answers.
    pub deadline_secs: u32,
}

/// A diplomatic offer between seats.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Offer {
    /// Proposer.
    pub from: SeatId,
    /// Recipient.
    pub to: SeatId,
    /// Free-form terms (untrusted text; always fenced before reaching a model).
    pub terms: String,
}

/// Something that happened in a match, published to spectators and MCP events.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Event {
    /// A new season began.
    SeasonStarted(MatchId, Season),
    /// A moment opened for a seat.
    MomentOpened(Moment),
    /// A territory changed owner.
    TerritoryChanged(MatchId, TerritoryId, Option<SeatId>),
    /// The match ended.
    MatchEnded(MatchId),
}
