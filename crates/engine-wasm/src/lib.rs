//! The engine in the browser: a JSON-in, JSON-out API over [`mandate_engine`], compiled
//! to WebAssembly so the site, the MCP App views and the earthciv plugin replay and play
//! matches with state hashes identical to the native engine.
//!
//! [`api::Session`] is plain safe Rust and is tested natively. `ffi` is the thin
//! set of exports the JS loader (`js/mandate-engine.js`) calls.

pub mod api;
mod ffi;
