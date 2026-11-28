//! Service traits. Each has a mock in [`crate::mocks`] so workstreams build in parallel.

use crate::{Event, MatchId, MatchState, Moment, PlayerId, Result, SeatId};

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
