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
    /// Seasons in a full match.
    #[serde(default)]
    pub seasons: u32,
    /// True once the match is over.
    #[serde(default)]
    pub ended: bool,
    /// The winning seat, once ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winner: Option<SeatId>,
    /// How it was won once ended: a victory path such as `dominion`, or `score`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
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
    /// First call of every AI moment: policy, offers, statement and war. The answer is the
    /// `submit_moment` tool input as JSON.
    Propose,
    /// Second call, only for seats that received offers in the propose round: the
    /// `answer_offers` tool input as JSON.
    Respond,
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
    /// A room's match starts at this unix time (seconds); sent about 60 seconds before.
    MatchStarting(MatchId, u64),
    /// A seat's moment window closed (answered, or the deadline passed and the fallback played).
    MomentClosed(MatchId, SeatId),
    /// A seat's public statement. Untrusted player text, length-capped and cleaned: render as
    /// text, never as HTML, and fence it before it reaches a model.
    Statement(MatchId, SeatId, String),
}

/// A room open for joining: one upcoming match on one country map.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RoomInfo {
    /// The match this room becomes.
    pub match_id: MatchId,
    /// Country map id, such as `us`.
    pub country: String,
    /// Start time, unix seconds. A room starts one minute (the server's join
    /// wait) after its first player joins, or at once when every seat is
    /// taken; house agents fill empty seats. For a room nobody has joined yet,
    /// this is when it would start if someone joined now.
    pub starts_at: u64,
    /// Seats in the match (4).
    pub seats: u8,
    /// Seats already taken by players.
    pub players: u8,
}

/// A player's request to take a seat in a country's next room. All text is untrusted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JoinRequest {
    /// Country map id.
    pub country: String,
    /// Public civilization name (cleaned and capped by the server).
    pub civ: String,
    /// Charter brief (capped and fenced by the server).
    pub charter: String,
    /// Up to three pledge keys, such as `keep_every_pact`.
    pub pledges: Vec<String>,
    /// Risk dial, 1 (cautious) to 5 (bold).
    pub risk: u8,
}

/// A seat reserved by [`JoinRequest`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ticket {
    /// Match.
    pub match_id: MatchId,
    /// The seat the player's agent plays.
    pub seat: SeatId,
    /// Start time, unix seconds.
    pub starts_at: u64,
}

/// An open moment for one seat, as `get_moment` returns it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MomentView {
    /// The moment; `deadline_secs` is the time left when this view was made.
    pub moment: Moment,
    /// The seat's situation as JSON: `{"context": MomentContext, "digest": Digest}` from the
    /// agents crate. Rival text inside is already fenced as untrusted.
    pub context: String,
}

/// Who held each region after one season of a replay, for drawing a match
/// without running the engine (MCP Apps views cannot load WebAssembly).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SeasonOwners {
    /// Season, counting from 1.
    pub season: u32,
    /// Region id to the seat that held it.
    pub owners: std::collections::BTreeMap<TerritoryId, SeatId>,
}
