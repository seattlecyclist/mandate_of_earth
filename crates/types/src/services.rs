//! Service traits. Each has a mock in [`crate::mocks`] so workstreams build in parallel.

use crate::{
    Event, FeedbackConsent, FeedbackContext, FeedbackId, FeedbackReceipt, FeedbackReport,
    FeedbackUpdate, MatchId, MatchState, Moment, PlayerId, Result, SeatId,
};

/// Runs matches; implemented by `match-server`.
pub trait MatchService {
    /// Current public state.
    fn state(&self, id: &MatchId) -> Result<MatchState>;
    /// Answer an open moment for a seat.
    fn answer(&self, id: &MatchId, seat: &SeatId, moment: &Moment, answer: &str) -> Result<()>;
    /// Events after a cursor, for MCP events and SSE.
    fn events_since(&self, id: &MatchId, cursor: u64) -> Result<Vec<Event>>;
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
