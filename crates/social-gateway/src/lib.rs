//! Social gateway (workstream I): approval tokens, share links, connected posting.
//!
//! The rule everything here enforces: an agent may draft a post, but only a
//! human approval of the exact text yields a single-use token, and nothing is
//! posted without one.

pub mod approval;
pub mod clock;
pub mod platform;

pub use approval::{Approvals, Grant, GrantStore, MemoryGrants, APPROVAL_TTL_SECS};
pub use clock::{Clock, ManualClock, SystemClock};
pub use platform::{Gateway, MockPlatform, PlatformClient};
