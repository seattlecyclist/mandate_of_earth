//! Mandate of Earth MCP gateway: the remote MCP server that makes the game
//! playable from Claude and any other MCP client (spec §17).
//!
//! [`server::MoeServer`] is the handler. It is transport-agnostic: the
//! `mandate-mcp` binary serves it over Streamable HTTP or stdio.

pub mod apps;
pub mod auth;
pub mod board;
pub mod board_data;
pub mod charters;
pub mod events;
pub mod feedback;
pub mod game;
pub mod identity;
pub mod onboarding;
pub mod phone;
pub mod race;
pub mod replay;
pub mod rooms;
pub mod server;
pub mod since;
pub mod social;
pub mod wait;
pub mod war_room;
pub mod webhook;
pub mod world;

pub use server::MoeServer;
