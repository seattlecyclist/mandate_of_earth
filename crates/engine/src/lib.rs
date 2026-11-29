//! Mandate of Earth engine: a seeded, deterministic, fixed-point simulation of
//! blocs competing on a real country map (spec §5 to §8 and §2).
//!
//! Pure Rust, no I/O, no floats in state, no unsafe code. The same map, tuning,
//! seed and moment inputs always give the same state hash after every season,
//! on native and WASM alike, so a log of inputs is a complete, verifiable replay.
//!
//! ```
//! use std::sync::Arc;
//! use mandate_engine::{Map, Match, Tuning, testmap};
//! let map = Arc::new(Map::load(&testmap::grid(8, 6, 1)).unwrap());
//! let mut m = Match::new(map.clone(), Arc::new(Tuning::default()), 42, 4).unwrap();
//! m.run_to_end();
//! let again = mandate_engine::replay(map, Arc::new(Tuning::default()), m.log()).unwrap();
//! assert_eq!(again.hash(), m.state().hash());
//! ```

// Index loops read more clearly than iterator chains in simulation code.
#![allow(clippy::needless_range_loop)]

pub mod blocs;
pub mod diplomacy;
pub mod events;
pub mod executor;
pub mod fixed;
pub mod game;
pub mod hash;
pub mod map;
pub mod military;
pub mod moments;
pub mod policy;
pub mod rng;
pub mod score;
pub mod season;
pub mod state;
pub mod testmap;
pub mod tuning;
pub mod victory;

pub use diplomacy::{Offer, OfferInput, Pact, PactKind};
pub use events::SeasonEvent;
pub use fixed::Fx;
pub use game::{replay, replay_each, LoggedInput, Match, MatchLog, MomentInput};
pub use map::Map;
pub use moments::Due;
pub use policy::{ActionKind, BidStyle, Policy, PolicyInput};
pub use score::{Charter, Pledge, Standing};
pub use state::State;
pub use tuning::Tuning;
pub use victory::{Outcome, Path};
