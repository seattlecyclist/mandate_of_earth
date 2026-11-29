//! App-only tools the views in Claude call: `spectate` (the public match
//! feed, because a view's CSP allows no network of its own) and `view_log`
//! (one log line per view stage, to see what happens inside Claude's frame).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mandate_types::{Event, PlayerId};

/// `spectate` calls per player per minute (a poll every 2 s, plus slack).
pub const SPECTATE_PER_MINUTE: u32 = 45;
/// `get_board_data` calls per player per minute (signed-out callers share one budget).
pub const BOARD_DATA_PER_MINUTE: u32 = 12;
/// `view_log` calls per player per minute.
pub const VIEW_LOG_PER_MINUTE: u32 = 20;
/// Events returned per `spectate` call at most.
pub const MAX_EVENTS: usize = 200;
/// Longest `view_log` message kept, in characters.
pub const MESSAGE_MAX: usize = 200;
/// Players tracked per limiter at most; a full table drops expired windows first.
const MAX_TRACKED: usize = 8192;

/// `spectate` arguments.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoardDataArgs {
    /// Country id, such as `us`.
    pub country: String,
}

/// `spectate` arguments.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpectateArgs {
    /// Match id.
    pub match_id: String,
    /// The cursor the last call returned; 0 or absent for the start.
    #[serde(default)]
    pub cursor: u64,
}

/// A view of ours.
#[derive(Debug, Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs)]
pub enum View {
    Lobby,
    Editor,
    MatchLive,
    Replay,
    Rules,
    World,
}

/// How far a view got.
#[derive(Debug, Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Stage {
    Booted,
    Initialized,
    Rendered,
    Error,
}

/// `view_log` arguments.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewLogArgs {
    /// Which view.
    pub view: View,
    /// How far it got.
    pub stage: Stage,
    /// Short detail, such as an error message (cut to 200 characters).
    #[serde(default)]
    pub message: Option<String>,
}

impl ViewLogArgs {
    /// The log fields, cleaned: names from the enums, the message cut and
    /// stripped of control characters.
    pub fn fields(&self) -> (String, String, String) {
        let name = |v: &dyn std::fmt::Debug| {
            let s = format!("{v:?}");
            let mut out = String::new();
            for (i, c) in s.chars().enumerate() {
                if c.is_ascii_uppercase() && i > 0 {
                    out.push('-');
                }
                out.push(c.to_ascii_lowercase());
            }
            out
        };
        let msg: String = self
            .message
            .as_deref()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .take(MESSAGE_MAX)
            .collect();
        (name(&self.view), name(&self.stage), msg)
    }
}

/// Events a spectator may see: everything but a seat's Red Phone state.
pub fn public(e: &Event) -> bool {
    !matches!(e, Event::DraftReady(..) | Event::CommanderPicked(..))
}

/// A fixed-window limit per player.
pub struct Limiter {
    per_minute: u32,
    seen: Mutex<HashMap<PlayerId, (Instant, u32)>>,
}

impl Limiter {
    /// At most `per_minute` calls per player per minute.
    pub fn new(per_minute: u32) -> Self {
        Self {
            per_minute,
            seen: Mutex::default(),
        }
    }

    /// Whether this call is within the limit (and count it).
    pub fn allow(&self, p: &PlayerId) -> bool {
        let minute = Duration::from_secs(60);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= MAX_TRACKED && !seen.contains_key(p) {
            seen.retain(|_, (t, _)| t.elapsed() < minute);
            if seen.len() >= MAX_TRACKED {
                return false;
            }
        }
        let e = seen.entry(p.clone()).or_insert((Instant::now(), 0));
        if e.0.elapsed() >= minute {
            *e = (Instant::now(), 0);
        }
        e.1 += 1;
        e.1 <= self.per_minute
    }
}

/// The limiters for the app-only tools.
pub struct Limits {
    /// For `spectate`.
    pub spectate: Limiter,
    /// For `view_log`.
    pub view_log: Limiter,
    /// For `get_board_data`.
    pub board_data: Limiter,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            spectate: Limiter::new(SPECTATE_PER_MINUTE),
            view_log: Limiter::new(VIEW_LOG_PER_MINUTE),
            board_data: Limiter::new(BOARD_DATA_PER_MINUTE),
        }
    }
}
