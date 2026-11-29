//! `get_moment`'s long poll: hold the call until the match starts or a moment the
//! seat has not answered opens, so an agent never needs a shell to wait.

use mandate_types::{MatchId, Moment, MomentView, PlayerId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The longest a single `get_moment` call waits. Below common client tool timeouts.
pub const MAX_WAIT_SECS: u32 = 40;
/// How often a waiting call looks again.
pub const POLL: Duration = Duration::from_millis(750);
/// Calls waiting at once across the server. Past it, calls answer at once.
pub const MAX_WAITERS: usize = 512;
const MAX_ANSWERED: usize = 8192;
const ANSWER_KEPT: Duration = Duration::from_secs(3600);

type Key = (PlayerId, MatchId);

struct Answered {
    moment: String,
    /// The player's Red Phone order was already in when the agent answered.
    ordered: bool,
    at: Instant,
}

fn ordered(v: &MomentView) -> bool {
    v.commander.as_ref().is_some_and(|c| c.order.is_some())
}

/// Waiting slots, and the moment each player last answered per match.
pub struct Waits {
    slots: Arc<Semaphore>,
    answered: Mutex<HashMap<Key, Answered>>,
}

impl Default for Waits {
    fn default() -> Self {
        Waits {
            slots: Arc::new(Semaphore::new(MAX_WAITERS)),
            answered: Mutex::default(),
        }
    }
}

fn moment_key(m: &Moment) -> String {
    format!("{}/{:?}", m.season.0, m.kind)
}

impl Waits {
    /// A slot to wait in, or `None` when the server is at its limit.
    pub fn slot(&self) -> Option<OwnedSemaphorePermit> {
        self.slots.clone().try_acquire_owned().ok()
    }

    /// The player's agent answered this moment (as `get_moment` showed it).
    pub fn answered(&self, p: &PlayerId, id: &MatchId, v: &MomentView) {
        let mut a = self.answered.lock().unwrap_or_else(|e| e.into_inner());
        if a.len() >= MAX_ANSWERED {
            a.retain(|_, x| x.at.elapsed() < ANSWER_KEPT);
        }
        if a.len() < MAX_ANSWERED {
            let x = Answered {
                moment: moment_key(&v.moment),
                ordered: ordered(v),
                at: Instant::now(),
            };
            a.insert((p.clone(), id.clone()), x);
        }
    }

    /// Whether the agent has nothing new to do on this moment: it answered it,
    /// and no Red Phone order came in since.
    pub fn is_answered(&self, p: &PlayerId, id: &MatchId, v: &MomentView) -> bool {
        let a = self.answered.lock().unwrap_or_else(|e| e.into_inner());
        a.get(&(p.clone(), id.clone()))
            .is_some_and(|x| x.moment == moment_key(&v.moment) && (x.ordered || !ordered(v)))
    }
}

/// The wait a call asked for, capped.
pub fn wanted(secs: u32) -> Duration {
    Duration::from_secs(u64::from(secs.min(MAX_WAIT_SECS)))
}

/// What one look at the seat found.
pub enum Poll {
    /// A moment is open, with the seats' public standing.
    Open(Box<MomentView>, Vec<mandate_types::PublicBloc>),
    /// The match runs, with no moment open for the seat.
    Idle,
    /// The match is over; its final state when the server still has it.
    Ended(Option<Box<mandate_types::MatchState>>),
    /// The seat is held but the match has not started.
    NotStarted,
}
