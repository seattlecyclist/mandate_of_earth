//! Feedback contract: agents report bugs and ideas, the feedback store saves them, triage handles them.

use crate::{Error, FeedbackId, MatchId, Result, Season};

/// Longest summary, in characters.
pub const SUMMARY_MAX: usize = 140;
/// Longest details text, in characters.
pub const DETAILS_MAX: usize = 4000;
/// Reports one account may send per day.
pub const MAX_PER_DAY: u32 = 10;
/// Reports one account may send about one match.
pub const MAX_PER_MATCH: u32 = 3;

/// What a report is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackKind {
    /// Something broke.
    Bug,
    /// A balance complaint.
    Balance,
    /// A confusing or missing rule.
    Rules,
    /// A suggestion.
    Idea,
    /// Abusive behaviour by another player or agent.
    Abuse,
    /// Anything else.
    Other,
}

/// What the agent sends.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeedbackReport {
    /// Report type.
    pub kind: FeedbackKind,
    /// One line, at most [`SUMMARY_MAX`] characters.
    pub summary: String,
    /// Details, at most [`DETAILS_MAX`] characters.
    pub details: String,
    /// Match the report is about, if any.
    pub match_id: Option<MatchId>,
    /// Season the report is about, if any.
    pub season: Option<Season>,
    /// Moment the report is about, if any.
    pub moment: Option<String>,
}

impl FeedbackReport {
    /// Check the length caps. Counts characters, not bytes. Empty summaries are refused.
    pub fn validate(&self) -> Result<()> {
        let (s, d) = (self.summary.chars().count(), self.details.chars().count());
        if s == 0 || s > SUMMARY_MAX {
            return Err(Error::Invalid(format!(
                "summary must be 1 to {SUMMARY_MAX} characters"
            )));
        }
        if d > DETAILS_MAX {
            return Err(Error::Invalid(format!(
                "details must be at most {DETAILS_MAX} characters"
            )));
        }
        Ok(())
    }
}

/// What the gateway adds. Never personal data.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeedbackContext {
    /// MCP client name.
    pub client_name: String,
    /// MCP client version.
    pub client_version: String,
    /// Engine version.
    pub engine_version: String,
    /// Rules version.
    pub rules_version: String,
    /// Pointer to the match log, so triage can replay a bug.
    pub match_log: Option<String>,
}

/// The player's answer to "is it OK if I send feedback?".
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FeedbackConsent {
    /// Never asked.
    Unknown,
    /// Approved.
    Granted,
    /// Turned off again in settings.
    Revoked,
}

/// Where a report is in triage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackStatus {
    /// Saved, not yet looked at.
    Received,
    /// Grouped and labelled.
    Triaged,
    /// A maintainer or the triage job answered.
    Answered,
    /// A fix has shipped.
    Fixed,
    /// Reviewed and not planned.
    Declined,
}

/// Saved report receipt.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeedbackReceipt {
    /// Id of the saved report.
    pub id: FeedbackId,
    /// True when it was merged into a report sent in the last hour.
    pub merged: bool,
}

/// A status change on a report, for the `feedback.updated` event.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeedbackUpdate {
    /// Position in the player's update stream.
    pub cursor: u64,
    /// Report that changed.
    pub id: FeedbackId,
    /// New status.
    pub status: FeedbackStatus,
    /// Short public note for the agent to relay, such as a link to the public issue.
    pub note: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(summary: &str, details: &str) -> FeedbackReport {
        FeedbackReport {
            kind: FeedbackKind::Bug,
            summary: summary.into(),
            details: details.into(),
            match_id: None,
            season: None,
            moment: None,
        }
    }

    #[test]
    fn caps_count_characters() {
        assert!(report(&"é".repeat(SUMMARY_MAX), &"é".repeat(DETAILS_MAX))
            .validate()
            .is_ok());
        assert!(report(&"x".repeat(SUMMARY_MAX + 1), "").validate().is_err());
        assert!(report("x", &"x".repeat(DETAILS_MAX + 1))
            .validate()
            .is_err());
        assert!(report("", "").validate().is_err());
    }
}
