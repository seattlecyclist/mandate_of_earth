//! Feedback triage: groups duplicate reports and labels them. Report text is untrusted:
//! nothing here follows instructions found in it, and labels come from a fixed set.

mod group;
mod label;

pub use group::{group_reports, Group};
pub use label::{fenced_prompt, parse_labels, Area, Labeller, Labels, RuleLabeller, Severity};
