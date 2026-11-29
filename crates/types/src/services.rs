//! Service traits. Each has a mock in [`crate::mocks`] so workstreams build in parallel.

use crate::{CivLook, CountryTally, MatchInfluence};
use crate::{
    Command, Draft, Error, Event, FeedbackConsent, FeedbackContext, FeedbackId, FeedbackReceipt,
    FeedbackReport, FeedbackUpdate, JoinRequest, MatchId, MatchState, Moment, MomentView, PlayerId,
    Result, RoomInfo, SeasonOwners, SeatId, Ticket, World,
};
use crate::{LiveMatch, PrivateRoom, RecentMatch, RoomView};

/// Runs matches; implemented by `match-server`. Every method is non-blocking.
///
/// Seat methods trust the `seat` argument, so callers must resolve it from the signed-in
/// player with [`MatchService::seat_of`] and never take it from agent input.
pub trait MatchService {
    /// Current public state.
    fn state(&self, id: &MatchId) -> Result<MatchState>;
    /// Answer an open moment for a seat: `moment` is the one from [`MatchService::moment`] and
    /// `answer` the tool input JSON for its kind. `Invalid` when no such moment is open or the
    /// seat already answered it; `Limit` when the answer is too large.
    fn answer(&self, id: &MatchId, seat: &SeatId, moment: &Moment, answer: &str) -> Result<()>;
    /// Events from `cursor` (the count of events already seen), for MCP events and SSE.
    fn events_since(&self, id: &MatchId, cursor: u64) -> Result<Vec<Event>>;
    /// Rooms open for joining, soonest first.
    fn rooms(&self) -> Result<Vec<RoomInfo>> {
        Err(Error::NotFound("rooms".into()))
    }
    /// Public rooms for Muster Hall, with their seats, soonest first. Never lists private rooms.
    fn room_views(&self) -> Result<Vec<RoomView>> {
        Err(Error::NotFound("rooms".into()))
    }
    /// Matches in progress, for the lobby's live board.
    fn live_matches(&self) -> Result<Vec<LiveMatch>> {
        Err(Error::NotFound("matches".into()))
    }
    /// The last `limit` finished matches, newest first.
    fn recent_matches(&self, limit: usize) -> Result<Vec<RecentMatch>> {
        let _ = limit;
        Err(Error::NotFound("matches".into()))
    }
    /// Open a private room with the host in it. One open private room per player (`Limit` otherwise).
    /// An empty `req.civ` means the host's saved agent name.
    fn create_private(&self, host: &PlayerId, req: &JoinRequest) -> Result<PrivateRoom> {
        let _ = (host, req);
        Err(Error::NotFound("private rooms".into()))
    }
    /// Take a seat in a private room by its code (`NotFound("unknown")` or `NotFound("closed")`).
    fn join_code(&self, player: &PlayerId, code: &str, req: &JoinRequest) -> Result<Ticket> {
        let _ = (player, code, req);
        Err(Error::NotFound("private rooms".into()))
    }
    /// Start the host's private room now; empty seats get house agents. `Forbidden` unless the host.
    fn start_private(&self, host: &PlayerId) -> Result<()> {
        let _ = host;
        Err(Error::NotFound("private rooms".into()))
    }
    /// A private room by code, for `/r/<code>`. `NotFound("closed")` once closed, `NotFound("unknown")` if never seen.
    fn private_view(&self, code: &str) -> Result<RoomView> {
        let _ = code;
        Err(Error::NotFound("unknown".into()))
    }
    /// The owner's private coaching view of their seat, authorised by the per-seat owner token from the
    /// join link (the token is minted and checked here, never by the gateway): `{seat, charter, policy,
    /// reason, moment, alerts, directive}` as a JSON string. `Forbidden` for any bad, expired or wrong-match token.
    fn owner_view(&self, id: &MatchId, token: &str) -> Result<String> {
        let _ = (id, token);
        Err(Error::NotFound("owner".into()))
    }
    /// The owner's one-line directive (up to 140 characters) for their seat, authorised like [`MatchService::owner_view`].
    fn owner_directive(&self, id: &MatchId, token: &str, text: &str) -> Result<()> {
        let _ = (id, token, text);
        Err(Error::NotFound("owner".into()))
    }
    /// Take a seat in the country's next room. One seat per player per room.
    fn join(&self, player: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        let _ = (player, req);
        Err(Error::NotFound("rooms".into()))
    }
    /// Start a match for this player at once, against house agents in every
    /// other seat, instead of waiting for a room. Limited per player and server.
    fn play_now(&self, player: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        let _ = (player, req);
        Err(Error::NotFound("play now".into()))
    }
    /// The seat a player holds in a match, if any.
    fn seat_of(&self, id: &MatchId, player: &PlayerId) -> Result<Option<SeatId>> {
        let _ = (id, player);
        Ok(None)
    }
    /// The owner token for the seat `player` holds in match or room `id`, for
    /// the private coaching link; `None` when they hold no seat there. The
    /// same token every time for one match and seat. Seat holder only.
    fn owner_token(&self, id: &MatchId, player: &PlayerId) -> Result<Option<String>> {
        let _ = (id, player);
        Ok(None)
    }
    /// The seat's pledges by key (`keep_every_pact`, `never_declare_war`,
    /// `no_region_below_W<n>`) and whether each is kept so far; final once
    /// the match has ended. Seat owner only: pledges are private.
    fn pledges(&self, id: &MatchId, seat: &SeatId) -> Result<Vec<(String, bool)>> {
        let _ = (id, seat);
        Ok(vec![])
    }
    /// The seat's open moment, if one is open now.
    fn moment(&self, id: &MatchId, seat: &SeatId) -> Result<Option<MomentView>> {
        let _ = (id, seat);
        Ok(None)
    }
    /// The player's one-line directive (up to 140 characters) for the seat's next or open moment.
    fn directive(&self, id: &MatchId, seat: &SeatId, text: &str) -> Result<()> {
        let _ = (id, seat, text);
        Err(Error::NotFound("directive".into()))
    }
    /// Red Phone: replace the seat's propose answer with `draft.options[0]` and
    /// keep the options for its player. Callable again until the deadline.
    /// Errors: `Invalid("locked")` once the player picked,
    /// `Limit("too_many_submissions")` past 8 submissions in one window.
    fn draft(&self, id: &MatchId, seat: &SeatId, moment: &Moment, draft: &Draft) -> Result<()> {
        let _ = (id, seat, moment, draft);
        Err(Error::NotFound("draft".into()))
    }
    /// Red Phone: the seat's player has the live view open. Call it whenever the
    /// view polls; a seat watched in the last minute gets the longer window
    /// and the 25 s pick clock.
    fn watching(&self, id: &MatchId, seat: &SeatId) -> Result<()> {
        let _ = (id, seat);
        Ok(())
    }
    /// Red Phone: the player's pick or order on the seat's open moment.
    /// Orders are taken from the moment the window opens; picks once a draft
    /// exists. Errors: `NotFound` with no open window, `Invalid("no_draft")`
    /// for a pick before the draft, `Invalid("too_late")` once the 25 s after
    /// the draft have passed, `Invalid("no_such_option")`.
    fn command(&self, id: &MatchId, seat: &SeatId, command: &Command) -> Result<()> {
        let _ = (id, seat, command);
        Err(Error::NotFound("command".into()))
    }
    /// The signed match log as JSON, once the match has ended.
    fn replay(&self, id: &MatchId) -> Result<String> {
        Err(Error::NotFound(id.0.clone()))
    }
    /// Region owners after every season of the ended match, replayed from its log.
    /// Empty when the service can't replay it.
    fn replay_seasons(&self, id: &MatchId) -> Result<Vec<SeasonOwners>> {
        let _ = id;
        Ok(vec![])
    }
    /// The public state after every season of an ended match (index 0 is
    /// after season 1), same shape as [`MatchService::state`], for stepping
    /// a replay. Empty when the service can't rebuild it.
    fn history(&self, id: &MatchId) -> Result<Vec<MatchState>> {
        let _ = id;
        Ok(vec![])
    }
    /// The world map this era (see [`World::from_shares`]); `player` names the caller.
    fn world(&self, player: Option<&PlayerId>) -> Result<World> {
        let _ = player;
        Err(Error::NotFound("world".into()))
    }
}

/// The world across matches: influence won per era and the civilizations
/// that compete for it. Keys are civilization names and opaque player ids only.
pub trait WorldStore {
    /// Record an ended match's influence. Recording the same match again keeps the first.
    fn record_match(&self, m: &MatchInfluence) -> Result<()>;
    /// Every country's tally for an era.
    fn tallies(&self, era: &str) -> Result<Vec<CountryTally>>;
    /// Save the player's civilization (one per player; a new name replaces the old).
    /// The name is the player's agent name in every match: checked and cleaned
    /// with [`crate::name::check_name`], unique by [`crate::name::name_key`].
    /// `Invalid` when the name breaks a rule or another player or the house
    /// holds it; `Limit` when the name changed less than a day ago.
    fn save_civ(&self, player: &PlayerId, name: &str, look: &CivLook) -> Result<()>;
    /// The player's civilization name.
    fn civ_of(&self, player: &PlayerId) -> Result<Option<String>>;
    /// The player holding a civilization name (matched by its key).
    fn owner_of(&self, name: &str) -> Result<Option<PlayerId>>;
    /// Looks of the named civilizations that are stored, matched by name key
    /// and keyed by the name asked for.
    fn looks(&self, names: &[String]) -> Result<std::collections::BTreeMap<String, CivLook>>;
}

/// Model calls for house seats; implemented by `house-proxy`.
pub trait HouseModel {
    /// Ask a model for a moment answer; returns text and cost in micro-dollars.
    fn complete(&self, prompt: &str) -> Result<(String, u64)>;
}

/// Encrypted storage of personal data; implemented by `pii-vault`.
pub trait PiiVault {
    /// Store an email, returning an opaque blind index.
    fn store_email(&self, player: &PlayerId, email: &str) -> Result<String>;
    /// Look up a player by email blind index.
    fn find_by_email(&self, email: &str) -> Result<Option<PlayerId>>;
    /// Decrypt a player's email, only for sending verification or recovery mail.
    fn email_of(&self, player: &PlayerId) -> Result<Option<String>>;
    /// Store a social platform OAuth token (platform is lowercase, like `"bluesky"`).
    fn store_social_token(&self, player: &PlayerId, platform: &str, token: &str) -> Result<()>;
    /// Decrypt a social platform OAuth token.
    fn social_token(&self, player: &PlayerId, platform: &str) -> Result<Option<String>>;
    /// Crypto-shred every personal record of a player; returns how many went.
    fn forget_player(&self, player: &PlayerId) -> Result<u64>;
}

/// Social posting; implemented by `social-gateway`. Requires an approval token.
pub trait SocialPoster {
    /// Post text. Fails unless `approval_token` is valid for this exact text.
    fn post(
        &self,
        player: &PlayerId,
        platform: &str,
        text: &str,
        approval_token: &str,
    ) -> Result<String>;
}

/// Feedback store; implemented by `feedback`. Used by the MCP gateway's `report_feedback` tool.
/// The gateway asks the player (elicitation) and remembers a refusal for the session; the store
/// owns consent records, limits, duplicate merging and retention.
pub trait FeedbackStore {
    /// The player's consent record.
    fn consent(&self, player: &PlayerId) -> Result<FeedbackConsent>;
    /// Record the player's answer. `false` withdraws it. A held report is released on `true`.
    fn set_consent(&self, player: &PlayerId, granted: bool) -> Result<()>;
    /// Save a report. `Forbidden` unless consent is `Granted`; `Invalid` for caps; `Limit` for
    /// 10 a day or 3 per match. A duplicate sent within an hour is merged (`merged: true`).
    fn submit(
        &self,
        player: &PlayerId,
        report: FeedbackReport,
        ctx: FeedbackContext,
    ) -> Result<FeedbackReceipt>;
    /// For clients that cannot show a form: keep the report aside and return its id plus the
    /// one-click consent page. Approving there grants consent and releases the report.
    fn hold_for_consent(
        &self,
        player: &PlayerId,
        report: FeedbackReport,
        ctx: FeedbackContext,
    ) -> Result<(FeedbackId, String)>;
    /// Status changes after a cursor, for the `feedback.updated` event.
    fn updates_since(&self, player: &PlayerId, cursor: u64) -> Result<Vec<FeedbackUpdate>>;
    /// Delete every report and the consent record of a player; returns how many reports went.
    fn forget_player(&self, player: &PlayerId) -> Result<u64>;
}
