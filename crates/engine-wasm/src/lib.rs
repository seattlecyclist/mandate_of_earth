//! The engine in the browser: a JSON-in, JSON-out API over [`mandate_engine`], compiled
//! to WebAssembly so the site, the MCP App views and the earthciv plugin replay and play
//! matches with state hashes identical to the native engine.
//!
//! [`api::Session`] is safe Rust, tested natively; `ffi` is the three exports the JS loader calls.

pub mod api;
mod ffi;
