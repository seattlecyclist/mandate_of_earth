//! Mandate of Earth engine: a seeded, deterministic, fixed-point simulation of
//! blocs competing on a real country map (spec §5 to §8 and §2).
//!
//! Pure Rust, no I/O, no floats in state, no unsafe code. The same map, tuning,
//! seed and moment inputs always give the same state hash after every season,
//! on native and WASM alike, so a log of inputs is a complete, verifiable replay.

// Index loops read more clearly than iterator chains in simulation code.
#![allow(clippy::needless_range_loop)]

pub mod blocs;
pub mod fixed;
pub mod hash;
pub mod map;
pub mod rng;
pub mod testmap;

pub use fixed::Fx;
pub use map::Map;
