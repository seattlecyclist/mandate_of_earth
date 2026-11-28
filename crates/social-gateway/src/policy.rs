//! Limits so asking never feels like spam: at most one ask per match and three
//! per week, a one-week pause after two rejections in a row, and per-platform
//! or global opt-out. Pure and deterministic; the caller persists the ledger.

use std::collections::HashSet;

/// One week in seconds.
pub const WEEK_SECS: u64 = 7 * 24 * 3600;
/// Most asks per rolling week.
pub const MAX_ASKS_PER_WEEK: usize = 3;
/// Rejections in a row that trigger the pause.
pub const REJECTIONS_BEFORE_PAUSE: u32 = 2;

/// Why an ask is not allowed right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The player turned asks off.
    OptedOut,
    /// The player turned off this platform.
    PlatformOff,
    /// Already asked during this match.
    AlreadyAskedThisMatch,
    /// Three asks in the last week.
    WeeklyLimit,
    /// Paused until this time after repeated rejections.
    Paused(u64),
}

/// A player's ask history.
#[derive(Debug, Clone, Default)]
pub struct AskLedger {
    /// Unix seconds of each ask.
    pub asks: Vec<u64>,
    /// Matches already asked in.
    pub matches: HashSet<String>,
    /// Rejections since the last approval.
    pub rejections_in_a_row: u32,
    /// No asks before this time.
    pub paused_until: u64,
    /// All asks off.
    pub opted_out: bool,
    /// Platforms the player turned off.
    pub platforms_off: HashSet<String>,
}

impl AskLedger {
    /// May the agent ask about `platform` in `match_id` at `now`?
    pub fn check(&self, now: u64, match_id: &str, platform: &str) -> Result<(), Refusal> {
        if self.opted_out {
            return Err(Refusal::OptedOut);
        }
        if self.platforms_off.contains(&platform.to_ascii_lowercase()) {
            return Err(Refusal::PlatformOff);
        }
        if now < self.paused_until {
            return Err(Refusal::Paused(self.paused_until));
        }
        if self.matches.contains(match_id) {
            return Err(Refusal::AlreadyAskedThisMatch);
        }
        let recent = self
            .asks
            .iter()
            .filter(|t| now.saturating_sub(**t) < WEEK_SECS)
            .count();
        if recent >= MAX_ASKS_PER_WEEK {
            return Err(Refusal::WeeklyLimit);
        }
        Ok(())
    }

    /// Record that an ask was shown.
    pub fn record_ask(&mut self, now: u64, match_id: &str) {
        self.asks.push(now);
        self.matches.insert(match_id.to_string());
    }

    /// Record the human's answer. Two rejections in a row pause asks for a week.
    pub fn record_answer(&mut self, now: u64, approved: bool) {
        if approved {
            self.rejections_in_a_row = 0;
        } else {
            self.rejections_in_a_row += 1;
            if self.rejections_in_a_row >= REJECTIONS_BEFORE_PAUSE {
                self.paused_until = now + WEEK_SECS;
                self.rejections_in_a_row = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_per_match_three_per_week() {
        let mut l = AskLedger::default();
        assert!(l.check(0, "m1", "x").is_ok());
        l.record_ask(0, "m1");
        assert_eq!(l.check(10, "m1", "x"), Err(Refusal::AlreadyAskedThisMatch));
        l.record_ask(100, "m2");
        l.record_ask(200, "m3");
        assert_eq!(l.check(300, "m4", "x"), Err(Refusal::WeeklyLimit));
        assert!(l.check(WEEK_SECS + 1, "m4", "x").is_ok());
    }

    #[test]
    fn two_rejections_pause_a_week_and_approval_resets() {
        let mut l = AskLedger::default();
        l.record_answer(0, false);
        l.record_answer(5, true);
        l.record_answer(10, false);
        assert!(l.check(11, "m", "x").is_ok());
        l.record_answer(20, false);
        assert_eq!(l.check(21, "m", "x"), Err(Refusal::Paused(20 + WEEK_SECS)));
        assert!(l.check(20 + WEEK_SECS, "m", "x").is_ok());
    }

    #[test]
    fn opt_outs() {
        let mut l = AskLedger::default();
        l.platforms_off.insert("x".into());
        assert_eq!(l.check(0, "m", "X"), Err(Refusal::PlatformOff));
        assert!(l.check(0, "m", "bluesky").is_ok());
        l.opted_out = true;
        assert_eq!(l.check(0, "m", "bluesky"), Err(Refusal::OptedOut));
    }
}
