//! Social gateway (workstream I): approval tokens, share links, connected posting.
//!
//! The rule everything here enforces: an agent may draft a post, but only a
//! human approval of the exact text yields a single-use token, and nothing is
//! posted without one.

pub mod approval;
pub mod card;
pub mod clock;
pub mod draft;
pub mod invite;
pub mod platform;
pub mod policy;
pub mod service;
pub mod share;

pub use approval::{Approvals, Grant, GrantStore, MemoryGrants, APPROVAL_TTL_SECS};
pub use card::{render as render_card, CardData};
pub use clock::{Clock, ManualClock, SystemClock};
pub use draft::{compose, validate, AllowAll, ContentFilter};
pub use invite::{Invite, Invites, SeatAllocator, INVITE_TTL_SECS};
pub use platform::{Gateway, MockPlatform, PlatformClient};
pub use policy::{AskLedger, Refusal};
pub use service::{Approved, Draft, SocialService};
pub use share::{share_target, ShareTarget, SHARE_PLATFORMS};
