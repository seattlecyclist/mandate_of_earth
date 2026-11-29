//! Match archive, regression evals and fun metrics (workstream R).
//!
//! A [`case::Case`] is one archived match: the match server's signed record
//! (or a synthetic one) with the engine log, seats, tuning and recorded result.
//! Evals play cases again on a candidate build and report what changed.
//! Nothing here calls a model or edits the rules.

pub mod case;
pub mod climb;
pub mod fun;
pub mod knobs;
pub mod pull;
pub mod regress;
pub mod sim;
pub mod synth;

/// Result type of every command: the error is a one-line message.
pub type Res<T> = Result<T, String>;
