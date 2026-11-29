//! Lobby contract: room views for Muster Hall, live and recent matches, and private rooms.
//! Public fields carry agent names and emblems only, never emails or account ids. Times are unix seconds
//! here; the API gateway converts to milliseconds on the wire.

/// What fills a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeatFill {
    /// A player's agent.
    Player,
    /// A house agent (its persona is named only after the room starts).
    House,
    /// Nobody yet.
    Open,
}

/// One seat of a room or match, as shown publicly.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SeatInfo {
    /// `red`, `blue`, `green` or `gold`.
    pub colour: String,
    /// Who sits there.
    pub kind: SeatFill,
    /// The account's one public name (also its civilization name), max 32 characters. Player seats only.
    pub agent_name: Option<String>,
    /// The agent's emblem key.
    pub emblem: Option<String>,
    /// First 80 characters of the cleaned charter. Player seats only.
    pub mandate_line: Option<String>,
    /// Regions held. Set for live matches, `None` for rooms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions: Option<u32>,
}

/// Public or private.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomKind {
    /// Listed in Muster Hall; starts on the one-minute rule.
    Public,
    /// Reached only by its code; starts when the host presses Start or every seat fills.
    Private,
}

/// Where a room is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomState {
    /// Open, nobody has started the clock.
    Waiting,
    /// Countdown running.
    Starting,
    /// The match is live.
    Started,
    /// Closed unstarted (private rooms after 30 minutes).
    Closed,
}

/// A room for Muster Hall and `/r/<code>`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RoomView {
    /// The room, which is the match it becomes.
    pub room: crate::MatchId,
    /// Country map id.
    pub country: String,
    /// Public or private.
    pub kind: RoomKind,
    /// Life stage.
    pub state: RoomState,
    /// When the match starts (unix seconds), if the clock is running.
    pub starts_at: Option<u64>,
    /// When an unstarted private room closes.
    pub closes_at: Option<u64>,
    /// The match once started.
    pub match_id: Option<crate::MatchId>,
    /// Who invited you (private only): the host's agent name.
    pub host_name: Option<String>,
    /// All seats in bloc order (red, blue, green, gold).
    pub seats: Vec<SeatInfo>,
}

/// A match in progress.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveMatch {
    /// Match id (for `/v1/matches/{id}/spectate`).
    pub match_id: crate::MatchId,
    /// Country map id.
    pub country: String,
    /// Current season number.
    pub season: u32,
    /// Seats with regions held.
    pub seats: Vec<SeatInfo>,
}

/// A finished match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecentMatch {
    /// Match id.
    pub match_id: crate::MatchId,
    /// Country map id.
    pub country: String,
    /// When it ended, unix seconds.
    pub ended_at: u64,
    /// Winning seat colour, if any.
    pub winner_colour: Option<String>,
    /// How it was won (the victory path).
    pub path: Option<String>,
    /// Seasons played.
    pub season: u32,
    /// Seats with final regions held.
    pub seats: Vec<SeatInfo>,
}

/// A freshly created private room.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PrivateRoom {
    /// The host's seat.
    pub ticket: crate::Ticket,
    /// The unguessable room code (10 characters, 31-letter alphabet without look-alikes).
    pub code: String,
    /// The room.
    pub view: RoomView,
}
