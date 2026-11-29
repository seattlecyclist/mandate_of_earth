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
    Command, Commander, Draft, DraftCard, DraftOption, DraftSummary, Error, Event, MatchId,
    MatchState, Moment, MomentKind, MomentView, PlayerId, Result, SeatId, MAX_BRIEF, MAX_LABEL,
    MAX_OPTIONS, MAX_ORDER, MAX_PITCH,
};
use tokio::sync::Notify;
use tokio::time::Instant;

/// Largest answer accepted, in bytes.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024;
/// Longest directive, in characters.
pub const MAX_DIRECTIVE: usize = 140;
/// Most answers and drafts one seat may submit in one window.
pub const MAX_SUBMISSIONS: u8 = 8;
/// Most picks and orders one player may send in one window, so calls can't
/// flood the match's capped event list.
pub const MAX_CALLS: u8 = 8;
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
    /// When the window opened.
    pub opened: Instant,
    /// When the window closes.
    pub closes: Instant,
    /// The agent's latest answer. It may be replaced until the deadline,
    /// unless the player has picked an option.
    pub answer: Option<Answer>,
    /// Red Phone: the agent's draft as shown to its player (text cleaned).
    pub draft: Option<Draft>,
    /// The draft's options, validated; `options[0]` is the agent's plan.
    pub options: Vec<ValidPropose>,
    /// The player's call.
    pub commander: Option<Commander>,
    /// Answers and drafts submitted so far.
    pub submissions: u8,
    /// Picks and orders sent so far.
    pub calls: u8,
    /// The agent answered again after the player's order.
    pub after_order: bool,
}

impl Open {
    /// A fresh window.
    pub fn new(
        moment: Moment,
        ctx: MomentContext,
        view: String,
        opened: Instant,
        closes: Instant,
    ) -> Open {
        Open {
            moment,
            ctx,
            view,
            opened,
            closes,
            answer: None,
            draft: None,
            options: Vec::new(),
            commander: None,
            submissions: 0,
            calls: 0,
            after_order: false,
        }
    }

    /// When picks and orders stop: two thirds into the window (20 s of 30 s).
    pub fn pick_until(&self) -> Instant {
        self.opened + (self.closes - self.opened) * 2 / 3
    }

    /// Nothing more is expected before the deadline: the agent answered and
    /// offered its player no choice, or the player picked, or the agent
    /// answered again after the player's order.
    pub fn settled(&self) -> bool {
        let picked = self.commander.as_ref().is_some_and(|c| c.pick.is_some());
        picked || (self.answer.is_some() && (self.options.len() <= 1 || self.after_order))
    }

    /// The answer the engine plays: the player's pick, else the agent's latest.
    pub fn decided(&self) -> Option<Answer> {
        match self.commander.as_ref().and_then(|c| c.pick) {
            Some(i) => self
                .options
                .get(i as usize)
                .map(|p| Answer::Propose(Box::new(p.clone()))),
            None => self.answer.clone(),
        }
    }

    fn submit(&mut self) -> Result<()> {
        if self.commander.as_ref().is_some_and(|c| c.pick.is_some()) {
            return Err(Error::Invalid("locked".into()));
        }
        if self.submissions >= MAX_SUBMISSIONS {
            return Err(Error::Limit("too_many_submissions".into()));
        }
        if Instant::now() >= self.closes {
            return Err(Error::Invalid("the moment has closed".into()));
        }
        self.submissions += 1;
        if self.commander.as_ref().is_some_and(|c| c.order.is_some()) {
            self.after_order = true;
        }
        Ok(())
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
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

fn open_for<'a>(l: &'a mut Live, seat: &SeatId, moment: &Moment) -> Result<&'a mut Open> {
    l.open
        .get_mut(seat)
        .filter(|o| o.moment.kind == moment.kind && o.moment.season == moment.season)
        .ok_or_else(|| Error::Invalid("no such moment is open for this seat".into()))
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
        let o = l.open.get(seat)?;
        let now = Instant::now();
        let left = o.closes.saturating_duration_since(now);
        let pick_left = o.pick_until().saturating_duration_since(now);
        let now_ms = unix_ms();
        let mut v = MomentView::new(
            Moment {
                deadline_secs: left.as_secs() as u32,
                ..o.moment.clone()
            },
            o.view.clone(),
        );
        v.draft = o.draft.clone();
        v.commander = o.commander.clone();
        v.pick_until_secs = pick_left.as_secs() as u32;
        v.pick_until_ms = now_ms + pick_left.as_millis() as u64;
        v.deadline_ms = now_ms + left.as_millis() as u64;
        v.now_ms = now_ms;
        Some(v)
    }

    /// Accept a seat's answer to its open moment: right kind, inside the
    /// window, size-capped. A later answer replaces an earlier one (and the
    /// draft's option 0) until the deadline, unless the player has picked.
    /// Validation keeps only what is legal; the rest is dropped, not rejected.
    pub fn answer(&self, seat: &SeatId, moment: &Moment, text: &str) -> Result<()> {
        if text.len() > MAX_ANSWER_BYTES {
            return Err(Error::Limit("answer too large".into()));
        }
        let mut l = self.lock();
        let o = open_for(&mut l, seat, moment)?;
        o.submit()?;
        let a = match o.moment.kind {
            MomentKind::Respond => Answer::Respond(validate_respond(text, &o.ctx).0),
            _ => Answer::Propose(Box::new(validate_propose(text, &o.ctx).0)),
        };
        if let (Answer::Propose(p), Some(first)) = (&a, o.options.first_mut()) {
            *first = (**p).clone();
            if let Some(d) = o.draft.as_mut() {
                d.options[0].answer = text.to_string();
            }
        }
        o.answer = Some(a);
        drop(l);
        self.answered.notify_one();
        Ok(())
    }

    /// Red Phone: the agent's plan and up to two alternatives for its player.
    /// Replaces the seat's answer with option 0. Text is cleaned and capped;
    /// each option is validated like an answer.
    pub fn draft(&self, seat: &SeatId, moment: &Moment, d: &Draft) -> Result<()> {
        if d.options.is_empty() || d.options.len() > MAX_OPTIONS {
            return Err(Error::Invalid("a draft has 1 to 3 options".into()));
        }
        if d.options.iter().any(|o| o.answer.len() > MAX_ANSWER_BYTES) {
            return Err(Error::Limit("answer too large".into()));
        }
        let mut l = self.lock();
        let mid = l.state.id.clone();
        let o = open_for(&mut l, seat, moment)?;
        if o.moment.kind != MomentKind::Propose {
            return Err(Error::Invalid("drafts are for propose moments".into()));
        }
        o.submit()?;
        o.options = d
            .options
            .iter()
            .map(|x| validate_propose(&x.answer, &o.ctx).0)
            .collect();
        let shown = Draft {
            options: d
                .options
                .iter()
                .map(|x| DraftOption {
                    answer: x.answer.clone(),
                    label: clean(&x.label, MAX_LABEL),
                    pitch: clean(&x.pitch, MAX_PITCH),
                })
                .collect(),
            brief: clean(&d.brief, MAX_BRIEF),
            confidence: d.confidence.min(100),
        };
        let summary = DraftSummary {
            brief: shown.brief.clone(),
            confidence: shown.confidence,
            cards: shown
                .options
                .iter()
                .map(|x| DraftCard {
                    label: x.label.clone(),
                    pitch: x.pitch.clone(),
                })
                .collect(),
        };
        o.answer = Some(Answer::Propose(Box::new(o.options[0].clone())));
        o.draft = Some(shown);
        l.push(Event::DraftReady(mid, seat.clone(), summary));
        drop(l);
        self.answered.notify_one();
        Ok(())
    }

    /// Red Phone: the player's pick or order on the seat's open moment, until
    /// two thirds into the window. The latest call wins; a pick locks the
    /// agent's answer, an order is for the agent to follow when it answers again.
    pub fn command(&self, seat: &SeatId, c: &Command) -> Result<()> {
        let mut l = self.lock();
        let mid = l.state.id.clone();
        let o = l
            .open
            .get_mut(seat)
            .ok_or_else(|| Error::NotFound("no moment is open for this seat".into()))?;
        let now = Instant::now();
        if now >= o.pick_until() {
            return Err(Error::Invalid("too_late".into()));
        }
        if o.calls >= MAX_CALLS {
            return Err(Error::Limit("too_many_calls".into()));
        }
        let at_secs = now.saturating_duration_since(o.opened).as_secs() as u32;
        let (call, cmd) = match c {
            Command::Pick(i) => {
                if (*i as usize) >= o.options.len() {
                    return Err(Error::Invalid("no_such_option".into()));
                }
                (
                    Commander {
                        pick: Some(*i),
                        order: None,
                        at_secs,
                    },
                    Command::Pick(*i),
                )
            }
            Command::Order(text) => {
                if text.chars().count() > MAX_ORDER {
                    return Err(Error::Invalid("order over 140 characters".into()));
                }
                let t = clean(text, MAX_ORDER);
                if t.is_empty() {
                    return Err(Error::Invalid("order is empty".into()));
                }
                o.after_order = false;
                (
                    Commander {
                        pick: None,
                        order: Some(t.clone()),
                        at_secs,
                    },
                    Command::Order(t),
                )
            }
        };
        o.calls += 1;
        o.commander = Some(call);
        l.push(Event::CommanderPicked(mid, seat.clone(), cmd));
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
