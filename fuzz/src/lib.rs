//! Fuzz and property-test harness for every input that comes from outside.
//!
//! Each target takes raw bytes and must never panic, hang or allocate without
//! bound. The same functions run in three places:
//!
//! - `cargo test -p mandate-fuzz` (and so `just check`): a fixed number of
//!   seeded random cases plus every file in `fuzz/corpus/<target>/`. Fast and
//!   deterministic, so it is the per-PR fuzz smoke test.
//! - `fuzz/libfuzzer`: cargo-fuzz targets that call these functions, run for
//!   minutes to hours by the nightly workflow, never on PRs.
//! - Crash files found by the nightly run go into `fuzz/corpus/<target>/`, so
//!   the bug stays fixed.
//!
//! New parsers register here as their crates land (see `docs/threat-model.md`).

pub mod adapter;
pub mod engine;
pub mod gen;
pub mod targets;

/// A fuzz target: raw untrusted bytes in, panics are bugs.
pub type Target = fn(&[u8]);

/// Every target, by the name used for its corpus folder and cargo-fuzz binary.
pub const TARGETS: &[(&str, Target)] = &[
    ("moment_json", targets::moment_json),
    ("offer_json", targets::offer_json),
    ("event_json", targets::event_json),
    ("match_state_json", targets::match_state_json),
    ("structured_roundtrip", targets::structured_roundtrip),
    ("adapter_edition", adapter::adapter_edition),
    ("engine_session", engine::engine_session),
];

/// Inputs larger than this are ignored; gateways reject them before parsing.
pub const MAX_INPUT: usize = 64 * 1024;
