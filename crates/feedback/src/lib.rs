//! Feedback store: saves agent reports, remembers consent, enforces limits.
//!
//! The MCP gateway calls it through [`mandate_types::services::FeedbackStore`]. The triage job
//! reads reports and writes status changes through [`TriageSource`]. Report text is untrusted everywhere.

mod filter;
mod pg;
mod store;

pub use filter::{ControlCharFilter, TextFilter};
pub use pg::PgStore;
pub use store::{Clock, MemoryStore, StoredReport, SystemClock, TriageSource};
