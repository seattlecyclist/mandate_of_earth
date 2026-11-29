//! The `moe` command line and balance harness (workstream O).
//!
//! `moe run` plays one match locally from a map, a seed and scripted seats;
//! `moe verify` replays a saved log and checks every season's hash. Everything
//! is deterministic and costs no model tokens.

pub mod balance;
pub mod cmd;
pub mod cuts;
pub mod house;
pub mod land;
pub mod maps;
pub mod persona;
pub mod pick;
pub mod presets;
pub mod report;
pub mod seats;

/// Result type of every command: the error is a one-line message for the user.
pub type Res<T> = Result<T, String>;
