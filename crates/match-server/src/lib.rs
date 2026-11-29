//! Live match server (workstream E): rooms with four seats per country on a
//! timer, house agents in empty seats, the engine playing routine seasons, the
//! AI moments with per-moment deadlines and fallbacks, signed replayable logs,
//! and the events other services stream to players.
//!
//! Every agent answer is untrusted. It is validated by the agents crate into a
//! closed set of engine inputs ([`bridge`]) before the engine sees it, and the
//! engine only ever receives inputs in seat order, so arrival time never
//! changes an outcome.

pub mod actor;
pub mod bridge;
pub mod digest;
pub mod durable;
pub mod house;
pub mod live;
pub mod log;
pub mod owner;
pub mod rooms;
pub mod server;
pub mod store;
