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

use crate::actor::Pace;
use crate::owner::{best_path, Note, OwnerSeat, MAX_NOTES};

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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    /// When the window closes. Moves later on a late draft or an order,
    /// never past `opened + pace.cap`.
    pub closes: Instant,
    /// Timings.
    pub pace: Pace,
    /// The seat's player has the live view open (Red Phone).
    pub watched: bool,
    /// When the first draft arrived; the player's pick clock starts here.
    pub draft_at: Option<Instant>,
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
    /// A fresh window: `pace.player` long when the player watches, else
    /// `pace.player_unwatched`.
    pub fn new(
        moment: Moment,
        ctx: MomentContext,
        view: String,
        opened: Instant,
        pace: Pace,
        watched: bool,
    ) -> Open {
        let len = if watched {
            pace.player
        } else {
            pace.player_unwatched
        };
        Open {
            moment,
            ctx,
            view,
            opened,
            closes: opened + len.min(pace.cap),
            pace,
            watched,
            draft_at: None,
            answer: None,
            draft: None,
            options: Vec::new(),
            commander: None,
            submissions: 0,
            calls: 0,
            after_order: false,
        }
    }

    /// When picks and orders stop: `pace.pick` after the draft arrived.
    /// `None` before a draft (picks wait, orders are taken).
    pub fn pick_until(&self) -> Option<Instant> {
        self.draft_at.map(|d| d + self.pace.pick)
    }

    /// The latest the window may close.
    pub fn cap(&self) -> Instant {
        self.opened + self.pace.cap
    }

    /// Move the deadline to `to` if that is later, within the cap. True if it moved.
    fn extend(&mut self, to: Instant) -> bool {
        let to = to.min(self.cap());
        if to > self.closes {
            self.closes = to;
            true
        } else {
            false
        }
    }

    fn order_pending(&self) -> bool {
        self.commander.as_ref().is_some_and(|c| c.order.is_some()) && !self.after_order
    }

    /// The seat has a final answer at `now`: the player picked; or the agent
    /// answered, no order waits on it, and either the player's order was
    /// answered, nobody watches, there was no choice to make, or the
    /// player's pick time is over.
    pub fn settled(&self, now: Instant) -> bool {
        let call = self.commander.as_ref();
        if call.is_some_and(|c| c.pick.is_some()) {
            return true;
        }
        if self.answer.is_none() || self.order_pending() {
            return false;
        }
        call.is_some_and(|c| c.order.is_some())
            || !self.watched
            || self.options.len() <= 1
            || self.pick_until().is_some_and(|p| now >= p)
    }

    /// Settled, or past its deadline.
    pub fn done(&self, now: Instant) -> bool {
        now >= self.closes || self.settled(now)
    }

    /// When this window next needs a look: its deadline, or the end of the
    /// pick time if that comes first.
    pub fn next_check(&self, now: Instant) -> Instant {
        match self.pick_until().filter(|p| *p > now) {
            Some(p) => p.min(self.closes),
            None => self.closes,
        }
    }

    /// The deadline in unix milliseconds.
    pub fn deadline_ms(&self) -> u64 {
        let now = Instant::now();
        let now_ms = unix_ms();
        if self.closes >= now {
            now_ms + (self.closes - now).as_millis() as u64
        } else {
            now_ms.saturating_sub((now - self.closes).as_millis() as u64)
        }
    }

    /// The window as it stands at `now`, with its clock as offsets from `now`,
    /// so another process can carry it on with the same time left.
    pub fn freeze(&self, now: Instant) -> Frozen {
        let ms = |d: std::time::Duration| d.as_millis() as u64;
        Frozen {
            moment: self.moment.clone(),
            ctx: self.ctx.clone(),
            view: self.view.clone(),
            watched: self.watched,
            opened_ago_ms: ms(now.saturating_duration_since(self.opened)),
            left_ms: ms(self.closes.saturating_duration_since(now)),
            draft_ago_ms: self.draft_at.map(|d| ms(now.saturating_duration_since(d))),
            answer: self.answer.clone(),
            draft: self.draft.clone(),
            options: self.options.clone(),
            commander: self.commander.clone(),
            submissions: self.submissions,
            calls: self.calls,
            after_order: self.after_order,
        }
    }

    /// Carry on a frozen window as if `at` were the instant it was frozen:
    /// the same time left, pick clock and cap, shifted by the pause.
    pub fn thaw(f: Frozen, at: Instant, pace: Pace) -> Open {
        let ms = std::time::Duration::from_millis;
        let back = |ago: u64| at.checked_sub(ms(ago)).unwrap_or(at);
        Open {
            moment: f.moment,
            ctx: f.ctx,
            view: f.view,
            opened: back(f.opened_ago_ms),
            closes: at + ms(f.left_ms),
            pace,
            watched: f.watched,
            draft_at: f.draft_ago_ms.map(back),
            answer: f.answer,
            draft: f.draft,
            options: f.options,
            commander: f.commander,
            submissions: f.submissions,
            calls: f.calls,
            after_order: f.after_order,
        }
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

/// An open window saved during a handover; see [`Open::freeze`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Frozen {
    /// The moment as shown to the seat.
    pub moment: Moment,
    /// What answers are validated against.
    pub ctx: MomentContext,
    /// The `get_moment` view.
    pub view: String,
    /// The seat's player had the live view open.
    pub watched: bool,
    /// Milliseconds the window had been open.
    pub opened_ago_ms: u64,
    /// Milliseconds it had left.
    pub left_ms: u64,
    /// Milliseconds since the first draft, if one arrived.
    pub draft_ago_ms: Option<u64>,
    /// The agent's latest answer.
    pub answer: Option<Answer>,
    /// The draft as shown.
    pub draft: Option<Draft>,
    /// The draft's validated options.
    pub options: Vec<ValidPropose>,
    /// The player's call.
    pub commander: Option<Commander>,
    /// Answers and drafts so far.
    pub submissions: u8,
    /// Picks and orders so far.
    pub calls: u8,
    /// The agent answered again after an order.
    pub after_order: bool,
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
    /// When each seat's player last had the live view open.
    pub watched: BTreeMap<SeatId, Instant>,
    /// Each player seat's owner coaching data. Private: only
    /// [`Handle::owner_view`] serves it.
    pub owner: BTreeMap<SeatId, OwnerSeat>,
    /// The signed log as JSON, once the match has ended.
    pub log: Option<String>,
    /// Each player seat's per-match pseudonym and stable player key, once the
    /// match has ended. Private: saved beside the log, never served.
    pub links: Vec<(String, String)>,
    /// The match was saved for another process and stopped here; calls get
    /// a "try again" answer until the new process has it.
    pub moved: bool,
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
                watched: BTreeMap::new(),
                owner: BTreeMap::new(),
                log: None,
                links: Vec::new(),
                moved: false,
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
        let pick_left = o
            .pick_until()
            .map(|p| p.saturating_duration_since(now))
            .unwrap_or_default();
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
        v.draft_at_ms = o
            .draft_at
            .map(|d| now_ms.saturating_sub(now.saturating_duration_since(d).as_millis() as u64));
        v.pick_until_secs = pick_left.as_secs() as u32;
        v.pick_until_ms = match o.pick_until() {
            Some(_) => now_ms + pick_left.as_millis() as u64,
            None => 0,
        };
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
        // The player's pick clock starts with the first draft; a late one
        // stretches the window so the player still gets the full pick time.
        let mut moved = None;
        if o.draft_at.is_none() {
            let now = Instant::now();
            o.draft_at = Some(now);
            let (pick, apply) = (o.pace.pick, o.pace.apply);
            if o.watched && o.extend(now + pick + apply) {
                moved = Some(o.deadline_ms());
            }
        }
        l.push(Event::DraftReady(mid.clone(), seat.clone(), summary));
        if let Some(ms) = moved {
            l.push(Event::MomentExtended(mid, seat.clone(), ms));
        }
        drop(l);
        self.answered.notify_one();
        Ok(())
    }

    /// Red Phone: the player's pick or order on the seat's open moment. Orders
    /// are taken from the first second; picks once a draft exists. Both stop
    /// `pace.pick` after the draft. The latest call wins; a pick locks the
    /// agent's answer; an order after the draft gives the agent `pace.reorder`
    /// more to answer it.
    pub fn command(&self, seat: &SeatId, c: &Command) -> Result<()> {
        let mut l = self.lock();
        let mid = l.state.id.clone();
        let o = l
            .open
            .get_mut(seat)
            .ok_or_else(|| Error::NotFound("no moment is open for this seat".into()))?;
        let now = Instant::now();
        if now >= o.closes || o.pick_until().is_some_and(|p| now >= p) {
            return Err(Error::Invalid("too_late".into()));
        }
        if matches!(c, Command::Pick(_)) && o.draft.is_none() {
            return Err(Error::Invalid("no_draft".into()));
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
        let reorder = o.pace.reorder;
        let moved =
            (matches!(cmd, Command::Order(_)) && o.draft.is_some() && o.extend(now + reorder))
                .then(|| o.deadline_ms());
        l.push(Event::CommanderPicked(mid.clone(), seat.clone(), cmd));
        if let Some(ms) = moved {
            l.push(Event::MomentExtended(mid, seat.clone(), ms));
        }
        drop(l);
        self.answered.notify_one();
        Ok(())
    }

    /// The seat's player has the live view open. A window already open for
    /// the seat gets the watched length and pick clock from now on.
    pub fn watching(&self, seat: &SeatId) {
        let mut l = self.lock();
        let now = Instant::now();
        l.watched.insert(seat.clone(), now);
        let mid = l.state.id.clone();
        let moved = l.open.get_mut(seat).and_then(|o| {
            if o.watched {
                return None;
            }
            o.watched = true;
            let full = o.opened + o.pace.player;
            o.extend(full).then(|| o.deadline_ms())
        });
        if let Some(ms) = moved {
            l.push(Event::MomentExtended(mid, seat.clone(), ms));
        }
        drop(l);
        self.answered.notify_one();
    }

    /// Whether the seat's player watched within the last minute.
    pub fn watched(&self, seat: &SeatId) -> bool {
        self.lock()
            .watched
            .get(seat)
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60))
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

    /// The owner coaching view of a player seat, as JSON; `None` for a seat
    /// no player holds. Private: charter, policy and the agent's reason.
    pub fn owner_view(&self, seat: &SeatId) -> Option<String> {
        let l = self.lock();
        let o = l.owner.get(seat)?;
        let mut charter = o.charter.clone();
        if let Some(c) = charter.as_object_mut() {
            c.insert("victory".into(), best_path(&l.state, seat));
        }
        let open = l.open.get(seat);
        let moment = serde_json::json!({
            "season": l.state.season.0 + 1,
            "open": open.is_some(),
            "deadline_ms": open.map(Open::deadline_ms),
        });
        let directive = o.note.as_ref().map(|n| {
            // An order waits until the agent answers after it; a directive
            // until the seat's next moment opens.
            let waiting = if n.order {
                open.is_some_and(|w| {
                    !w.after_order
                        && w.commander.as_ref().and_then(|c| c.order.as_ref()) == Some(&n.text)
                })
            } else {
                l.directives.get(seat) == Some(&n.text)
            };
            serde_json::json!({
                "text": n.text,
                "season": n.season + 1,
                "state": if waiting { "pending" } else { "read" },
            })
        });
        let v = serde_json::json!({
            "seat": seat.0,
            "ended": l.state.ended,
            "charter": charter,
            "policy": o.policy,
            "reason": o.reason,
            "moment": moment,
            "alerts": o.alerts,
            "pledges": o.pledges.iter().map(|(k, kept)| serde_json::json!({"pledge": k, "kept": kept})).collect::<Vec<_>>(),
            "directive": directive,
        });
        Some(v.to_string())
    }

    /// A player seat's pledges by key and whether each is kept so far (final
    /// once the match ends); `None` for a seat no player holds. Private.
    pub fn pledges(&self, seat: &SeatId) -> Option<Vec<(String, bool)>> {
        self.lock().owner.get(seat).map(|o| o.pledges.clone())
    }

    /// The owner's one-line directive: an order on the seat's open moment
    /// (the Red Phone path and its limits), else a directive for its next.
    pub fn owner_directive(&self, seat: &SeatId, text: &str) -> Result<()> {
        {
            let l = self.lock();
            let o = l
                .owner
                .get(seat)
                .ok_or_else(|| Error::Forbidden("not a player seat".into()))?;
            if o.notes >= MAX_NOTES {
                return Err(Error::Limit("too_many_directives".into()));
            }
        }
        let open = self.lock().open.contains_key(seat);
        let order = open
            && match self.command(seat, &Command::Order(text.to_string())) {
                Ok(()) => true,
                // The window closed meanwhile: it goes to the next moment.
                Err(Error::NotFound(_)) | Err(Error::Invalid(_))
                    if !self.lock().open.contains_key(seat) =>
                {
                    false
                }
                Err(e) => return Err(e),
            };
        if !order {
            self.directive(seat, text)?;
        }
        let mut l = self.lock();
        let season = l.state.season.0;
        let text = match order {
            true => l
                .open
                .get(seat)
                .and_then(|o| o.commander.as_ref())
                .and_then(|c| c.order.clone()),
            false => l.directives.get(seat).cloned(),
        }
        .unwrap_or_default();
        if let Some(o) = l.owner.get_mut(seat) {
            o.notes += 1;
            o.note = Some(Note {
                text,
                season,
                order,
            });
        }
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
