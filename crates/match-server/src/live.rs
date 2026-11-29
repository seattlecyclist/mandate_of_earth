//! The part of a running match that other threads read and write: the public
//! snapshot, the event list, open moment windows and directives. The match
//! actor owns everything else.
//!
//! Every method here is non-blocking (a short `std` mutex), so the gateways can
//! call it from sync code. Answers are validated against the seat's own
//! moment context the moment they arrive; nothing an agent sends reaches the
//! engine until the window closes, and then only in seat order.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use mandate_agents::fence::clean;
use mandate_agents::moment::{MomentContext, ValidPropose, ValidRespond};
use mandate_agents::{validate_propose, validate_respond};
use mandate_types::{
    Error, Event, MatchId, MatchState, Moment, MomentKind, MomentView, PlayerId, Result, SeatId,
};
use tokio::sync::Notify;
use tokio::time::Instant;

/// Largest answer accepted, in bytes.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024;
/// Longest directive, in characters.
pub const MAX_DIRECTIVE: usize = 140;
/// Most events kept per match. A match makes a few hundred; past the cap only
/// the end of the match is still recorded, so a cursor always means the same event.
pub const MAX_EVENTS: usize = 4_096;

/// A validated answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// To a propose moment.
    Propose(Box<ValidPropose>),
    /// To a respond moment.
    Respond(ValidRespond),
}

/// One seat's open moment window.
#[derive(Debug, Clone)]
pub struct Open {
    /// The moment as shown to the seat.
    pub moment: Moment,
    /// What answers are validated against.
    pub ctx: MomentContext,
    /// `{"context": .., "digest": ..}` JSON for `get_moment`.
    pub view: String,
    /// When the window closes.
    pub closes: Instant,
    /// The seat's answer, once given. Only the first is kept.
    pub answer: Option<Answer>,
}

/// Shared match data.
#[derive(Debug)]
pub struct Live {
    /// Public snapshot, refreshed after every season.
    pub state: MatchState,
    /// Every event so far; a cursor is an index into it.
    pub events: Vec<Event>,
    /// Open moments by seat.
    pub open: BTreeMap<SeatId, Open>,
    /// Which seat each player holds.
    pub players: BTreeMap<PlayerId, SeatId>,
    /// Directives waiting for each seat's next moment.
    pub directives: BTreeMap<SeatId, String>,
    /// The signed log as JSON, once the match has ended.
    pub log: Option<String>,
    /// Each player seat's per-match pseudonym and stable player key, once the
    /// match has ended. Private: saved beside the log, never served.
    pub links: Vec<(String, String)>,
}

impl Live {
    /// Append an event, keeping the cap.
    pub fn push(&mut self, e: Event) {
        if self.events.len() < MAX_EVENTS || matches!(e, Event::MatchEnded(_)) {
            self.events.push(e);
        }
    }
}

/// A cheap, cloneable handle on one match's shared data.
#[derive(Debug, Clone)]
pub struct Handle {
    live: Arc<Mutex<Live>>,
    /// Woken whenever an answer arrives, so a window can close early.
    pub answered: Arc<Notify>,
}

impl Handle {
    /// A handle for a match that has not played a season yet.
    pub fn new(state: MatchState, players: BTreeMap<PlayerId, SeatId>) -> Handle {
        Handle {
            live: Arc::new(Mutex::new(Live {
                state,
                events: Vec::new(),
                open: BTreeMap::new(),
                players,
                directives: BTreeMap::new(),
                log: None,
                links: Vec::new(),
            })),
            answered: Arc::new(Notify::new()),
        }
    }

    /// Lock the shared data. A panic elsewhere never poisons the match for readers.
    pub fn lock(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The match id.
    pub fn id(&self) -> MatchId {
        self.lock().state.id.clone()
    }

    /// Public state.
    pub fn state(&self) -> MatchState {
        self.lock().state.clone()
    }

    /// Events from `cursor`.
    pub fn events_since(&self, cursor: u64) -> Vec<Event> {
        let l = self.lock();
        let from = (cursor.min(l.events.len() as u64)) as usize;
        l.events[from..].to_vec()
    }

    /// The seat a player holds.
    pub fn seat_of(&self, player: &PlayerId) -> Option<SeatId> {
        self.lock().players.get(player).cloned()
    }

    /// The seat's open moment, with the time left.
    pub fn moment(&self, seat: &SeatId) -> Option<MomentView> {
        let l = self.lock();
        let o = l.open.get(seat).filter(|o| o.answer.is_none())?;
        let left = o.closes.saturating_duration_since(Instant::now());
        Some(MomentView {
            moment: Moment {
                deadline_secs: left.as_secs() as u32,
                ..o.moment.clone()
            },
            context: o.view.clone(),
        })
    }

    /// Accept a seat's answer to its open moment: right kind, inside the
    /// window, first answer only, size-capped. Validation keeps only what is
    /// legal; the rest of the answer is dropped, not rejected.
    pub fn answer(&self, seat: &SeatId, moment: &Moment, text: &str) -> Result<()> {
        if text.len() > MAX_ANSWER_BYTES {
            return Err(Error::Limit("answer too large".into()));
        }
        let mut l = self.lock();
        let o = l
            .open
            .get_mut(seat)
            .filter(|o| o.moment.kind == moment.kind && o.moment.season == moment.season)
            .ok_or_else(|| Error::Invalid("no such moment is open for this seat".into()))?;
        if o.answer.is_some() {
            return Err(Error::Invalid("this moment was already answered".into()));
        }
        if Instant::now() >= o.closes {
            return Err(Error::Invalid("the moment has closed".into()));
        }
        o.answer = Some(match o.moment.kind {
            MomentKind::Respond => Answer::Respond(validate_respond(text, &o.ctx).0),
            _ => Answer::Propose(Box::new(validate_propose(text, &o.ctx).0)),
        });
        drop(l);
        self.answered.notify_one();
        Ok(())
    }

    /// Store the player's directive for the seat's next moment (cleaned, capped).
    pub fn directive(&self, seat: &SeatId, text: &str) -> Result<()> {
        if text.chars().count() > MAX_DIRECTIVE {
            return Err(Error::Invalid("directive over 140 characters".into()));
        }
        let mut l = self.lock();
        if l.log.is_some() {
            return Err(Error::Invalid("the match has ended".into()));
        }
        l.directives
            .insert(seat.clone(), clean(text, MAX_DIRECTIVE));
        Ok(())
    }

    /// The signed log JSON, once the match has ended.
    pub fn replay(&self) -> Result<String> {
        self.lock()
            .log
            .clone()
            .ok_or_else(|| Error::NotFound("the match has not ended".into()))
    }
}
