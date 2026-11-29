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

/// `[seat, kind]` or `[seat, kind, civ]` rows, so older readers and
/// writers without the name still work.
mod seat_rows {
    use super::{SeatId, SeatKind};
    use serde::{Deserialize, Deserializer, Serializer};

    type Row = (SeatId, SeatKind, Option<String>);

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Three(SeatId, SeatKind, Option<String>),
        Two(SeatId, SeatKind),
    }

    pub fn serialize<S: Serializer>(rows: &[Row], s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = s.serialize_seq(Some(rows.len()))?;
        for (seat, kind, civ) in rows {
            match civ {
                Some(c) => seq.serialize_element(&(seat, kind, c))?,
                None => seq.serialize_element(&(seat, kind))?,
            }
        }
        seq.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Row>, D::Error> {
        Ok(Vec::<Wire>::deserialize(d)?
            .into_iter()
            .map(|w| match w {
                Wire::Three(a, b, c) => (a, b, c),
                Wire::Two(a, b) => (a, b, None),
            })
            .collect())
    }
}

/// Public snapshot of a match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchState {
    /// Match id.
    pub id: MatchId,
    /// Current season.
    pub season: Season,
    /// Seats and who controls them, with each seat's public civilization
    /// name (the player's agent name, or the house persona's). On the wire a
    /// row is `[seat, kind]` or `[seat, kind, civ]`.
    #[serde(with = "seat_rows")]
    pub seats: Vec<(SeatId, SeatKind, Option<String>)>,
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
    /// Public standing of each seat, in seat order: what the watch page needs to show
    /// research, renown, prosperity and the lead changing hands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocs: Vec<PublicBloc>,
}

/// One seat's public standing. Integers only, so the snapshot stays comparable.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PublicBloc {
    /// The seat.
    pub seat: SeatId,
    /// The bloc's name: its home capital region's name, fixed for the match.
    pub name: String,
    /// 1-based placing.
    pub place: u8,
    /// Score, rounded.
    pub score: i64,
    /// Current capital region.
    pub capital: TerritoryId,
    /// The capital it started with (Dominion counts these).
    pub home_capital: TerritoryId,
    /// Progress toward each victory path in permille: dominion, ascendancy, renown,
    /// prosperity, concord.
    pub progress: [u16; 5],
    /// One line per path, in the same order, saying what stands between the bloc and it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_notes: Vec<String>,
    /// Frontier research stages completed, 0 to 5.
    pub stages: u8,
    /// Seasons running at the Prosperity threshold.
    pub prosperity_streak: u8,
    /// Renown, rounded.
    pub renown: i64,
    /// Still holds land.
    pub alive: bool,
    /// Seats it is at war with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_war: Vec<SeatId>,
    /// `player` or `house`.
    #[serde(default = "player_kind", with = "kind_word")]
    pub kind: SeatKind,
    /// Player seats: the account's public agent name (also its civilization name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// House seats: the persona, such as `Industrialist`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona: Option<String>,
    /// The current capital's display name.
    #[serde(default)]
    pub capital_name: String,
    /// Regions held.
    #[serde(default)]
    pub regions: u32,
    /// Share of the country's regions held, in whole percent.
    #[serde(default)]
    pub land_pct: u8,
}

fn player_kind() -> SeatKind {
    SeatKind::PlayerMcp
}

/// `player` or `house` on the wire (an autopilot seat reads as house).
mod kind_word {
    use super::SeatKind;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(k: &SeatKind, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match k {
            SeatKind::PlayerMcp => "player",
            _ => "house",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SeatKind, D::Error> {
        Ok(match String::deserialize(d)?.as_str() {
            "player" => SeatKind::PlayerMcp,
            _ => SeatKind::House,
        })
    }
}

/// Something public that happened at a moment or in a season, for the watch page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Happening {
    /// War declared.
    War {
        /// Declared by.
        by: SeatId,
        /// Against.
        on: SeatId,
    },
    /// An offer was made. `kind` is the offer's snake_case name, such as `peace`.
    Offer {
        /// Offer id, as `Answer` names it.
        id: u32,
        /// Proposer.
        from: SeatId,
        /// Recipient.
        to: SeatId,
        /// Kind of offer.
        kind: String,
    },
    /// An offer was answered.
    Answer {
        /// The offer.
        id: u32,
        /// Proposer.
        from: SeatId,
        /// Recipient, who answered.
        to: SeatId,
        /// Kind of offer.
        kind: String,
        /// Accepted and its terms applied.
        accepted: bool,
    },
    /// A seat left a pact early.
    PactBroken {
        /// Who left.
        by: SeatId,
        /// The other party.
        with: SeatId,
        /// Kind of pact.
        kind: String,
    },
    /// A region changed hands by treaty.
    Ceded {
        /// The region.
        territory: TerritoryId,
        /// Gave it up.
        from: SeatId,
        /// Received it.
        to: SeatId,
    },
    /// A hazard hit a region.
    Shock {
        /// The region.
        territory: TerritoryId,
        /// Hazard, snake_case: storm, flood, quake, fire, drought.
        hazard: String,
        /// Share of the possible loss the region's defences avoided, permille.
        avoided_permille: u16,
    },
    /// An attack on a region, won or lost.
    Assault {
        /// Attacker.
        by: SeatId,
        /// Region it attacked from.
        from: TerritoryId,
        /// Region attacked.
        to: TerritoryId,
        /// The region fell.
        won: bool,
    },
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
    /// Red Phone: the seat's agent has a draft with options for its player to
    /// pick from. Seat owner only: never show it to other seats or spectators.
    DraftReady(MatchId, SeatId, DraftSummary),
    /// Red Phone: the seat's player picked an option or sent an order. Seat
    /// owner only: never show it to other seats or spectators.
    CommanderPicked(MatchId, SeatId, Command),
    /// A seat's moment window got a later deadline (unix milliseconds), after
    /// a late Red Phone draft or an order. No content: anyone may see it.
    MomentExtended(MatchId, SeatId, u64),
    /// Something public happened in this season: a war, an offer and its answer, a
    /// broken pact, a ceded region, a hazard or an attack.
    Happened(MatchId, Season, Happening),
}

/// Most options in a Red Phone draft: the agent's plan and two alternatives.
pub const MAX_OPTIONS: usize = 3;
/// Longest option label, in characters.
pub const MAX_LABEL: usize = 40;
/// Longest option pitch, in characters.
pub const MAX_PITCH: usize = 120;
/// Longest draft brief, in characters.
pub const MAX_BRIEF: usize = 200;
/// Longest commander order, in characters.
pub const MAX_ORDER: usize = 140;

/// One option in a Red Phone draft. All text is untrusted agent output.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DraftOption {
    /// The option as a `submit_moment` propose JSON, as `answer` takes it.
    pub answer: String,
    /// Short name, up to [`MAX_LABEL`] characters.
    pub label: String,
    /// One-line case for it, up to [`MAX_PITCH`] characters.
    pub pitch: String,
}

/// A seat's Red Phone draft: `options[0]` is the agent's plan (recommended),
/// `options[1..]` up to two alternatives.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    /// 1 to [`MAX_OPTIONS`] options.
    pub options: Vec<DraftOption>,
    /// The agent's two-line brief to its player, up to [`MAX_BRIEF`] characters.
    pub brief: String,
    /// The agent's confidence in `options[0]`, 0 to 100.
    pub confidence: u8,
}

/// An option as a card, without its answer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DraftCard {
    /// Short name.
    pub label: String,
    /// One-line case for it.
    pub pitch: String,
}

/// What [`Event::DraftReady`] carries.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DraftSummary {
    /// The agent's brief.
    pub brief: String,
    /// Confidence in card 0, 0 to 100.
    pub confidence: u8,
    /// One card per option; card 0 is the agent's plan.
    pub cards: Vec<DraftCard>,
}

/// The player's call during their seat's open moment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Play this draft option (0 to 2) and lock the agent out of changing it.
    Pick(u8),
    /// A free-text order (up to [`MAX_ORDER`] characters, cleaned) for the
    /// agent to follow when it resubmits. Untrusted: fenced before a model reads it.
    Order(String),
}

/// The player's latest call on an open moment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Commander {
    /// Picked option, if any.
    pub pick: Option<u8>,
    /// Order, if any (cleaned).
    pub order: Option<String>,
    /// Seconds into the window when it was made.
    pub at_secs: u32,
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
    /// Preferred seat colour (`red`, `blue`, `green` or `gold`). Granted when
    /// free, else the next free seat; the ticket says which seat was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<SeatId>,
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
    /// Red Phone: the seat's current draft, once one exists. Seat owner only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<Draft>,
    /// Red Phone: the player's call, once made. Seat owner only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commander: Option<Commander>,
    /// Red Phone: unix milliseconds when the draft arrived and the player's
    /// pick clock started; `None` before a draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_at_ms: Option<u64>,
    /// Seconds left until picks and orders stop being taken (0 once past).
    #[serde(default)]
    pub pick_until_secs: u32,
    /// Unix milliseconds when picks and orders stop being taken (0 if unknown).
    #[serde(default)]
    pub pick_until_ms: u64,
    /// Unix milliseconds when the window closes (0 if unknown).
    #[serde(default)]
    pub deadline_ms: u64,
    /// The server's clock when this view was made, unix milliseconds.
    #[serde(default)]
    pub now_ms: u64,
}

impl MomentView {
    /// A view with no Red Phone state.
    pub fn new(moment: Moment, context: String) -> MomentView {
        MomentView {
            moment,
            context,
            draft: None,
            commander: None,
            draft_at_ms: None,
            pick_until_secs: 0,
            pick_until_ms: 0,
            deadline_ms: 0,
            now_ms: 0,
        }
    }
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
