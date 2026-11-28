//! Agent side of Mandate of Earth (workstream C).
//!
//! At each AI moment a seat's agent makes two structured calls (spec §12):
//! *propose* and *respond*. This crate defines what those calls return
//! ([`moment`]), the tool definitions they are made through ([`tools`]), how
//! replies are checked and turned into fixed-point engine input
//! ([`validate`]), and how untrusted text is fenced before it reaches a model
//! ([`fence`]), how the two prompts are built with a cacheable stable prefix
//! ([`prompt`]), and the token budget that keeps matches affordable
//! ([`budget`]). The five house personas ([`persona`]) play either through a
//! model or as free scripted rules ([`scripted`]); [`harness`] plays one
//! moment for a model-backed seat and always yields valid engine input.
//!
//! Nothing here calls a model or the network. House model calls go through
//! `house-proxy`; tests use mocks and recorded replies only.

pub mod budget;
pub mod fence;
pub mod harness;
pub mod moment;
pub mod persona;
pub mod prompt;
pub mod sample;
pub mod scripted;
pub mod tools;
pub mod validate;

pub use fence::{clean, fence, FENCE_RULE};
pub use moment::{MomentContext, ProposeOutput, RespondOutput, ValidPropose, ValidRespond};
pub use validate::{validate_propose, validate_respond, Issue};
