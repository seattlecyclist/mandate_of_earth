//! The charter each player last saved with `save_charter` (or passed to a
//! join), so `join_room` and `create_private_room` can leave it out.
//! Held in memory: a server restart forgets it, and the join says so.

use crate::game::CharterArgs;
use mandate_types::PlayerId;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_KEPT: usize = 8192;
const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

/// Saved charters by player.
#[derive(Default)]
pub struct Charters(Mutex<HashMap<PlayerId, (CharterArgs, Instant)>>);

impl Charters {
    /// Keep `c` as the player's charter.
    pub fn save(&self, p: &PlayerId, c: &CharterArgs) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= MAX_KEPT && !m.contains_key(p) {
            m.retain(|_, (_, at)| at.elapsed() < KEPT_FOR);
            if m.len() >= MAX_KEPT {
                return;
            }
        }
        m.insert(p.clone(), (c.clone(), Instant::now()));
    }

    /// The player's saved charter, if any.
    pub fn get(&self, p: &PlayerId) -> Option<CharterArgs> {
        let m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.get(p)
            .filter(|(_, at)| at.elapsed() < KEPT_FOR)
            .map(|(c, _)| c.clone())
    }
}

/// What a join without a charter, and with none saved, answers.
pub const NO_CHARTER: &str = "no_charter: your player has no saved charter (or the server restarted since). Call save_charter, or pass charter to this tool.";
