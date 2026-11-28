//! Feedback triage: groups duplicate reports and labels them. Report text is untrusted:
//! nothing here follows instructions found in it, and labels come from a fixed set.

mod group;
mod label;
mod run;
mod sanitize;

pub use group::{group_reports, Group};
pub use label::{fenced_prompt, parse_labels, Area, Labeller, Labels, RuleLabeller, Severity};
pub use run::{run_once, NoReplay, Outcome, Replay, Replayer, MIN_REPORTERS};
pub use sanitize::{issue_draft, scrub, IssueDraft};
