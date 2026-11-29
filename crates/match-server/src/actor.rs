//! The match actor (spec §3, §4, §12): one tokio task per live match. It plays
//! routine seasons deterministically and, when the engine says moments are
//! due, runs two rounds:
//!
//! 1. **Propose**: every due seat sets policy, makes offers, posts a statement
//!    and may declare war, all at once and blind to each other.
//! 2. **Respond**: every seat that received offers answers them.
//!
//! Player seats get a window (30 s live); house seats run on blocking threads
//! with their own deadline. A seat that does not answer in time keeps its
//! policy and declines every offer. Inputs reach the engine only when the
//! window closes, in seat order, so speed never changes an outcome. At the end
//! the log is signed and kept for replay.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mandate_agents::budget::SeatBudget;
use mandate_agents::harness::{self, Source};
use mandate_agents::moment::{MomentContext, ValidPropose, ValidRespond};
use mandate_agents::persona::Persona;
use mandate_agents::prompt::Digest;
use mandate_engine::{Charter, Due, Map, Match, MatchLog, Pledge, SeasonEvent, Tuning};
use mandate_types::services::HouseModel;
use mandate_types::{
    Commander, Error, Event, Happening, MatchState, Moment, MomentKind, PublicBloc, Result, Season,
    SeatId, SeatKind,
};
use tokio::sync::watch;
use tokio::time::{sleep, sleep_until, timeout_at, Instant};

use crate::bridge::{self, seat};
use crate::digest::digest;
use crate::durable::{seal, FrozenRound, Journal, Saved, SAVED_VERSION};
use crate::house::{self, House};
use crate::live::{Answer, Handle, Open};
use crate::log::{CallRecord, MomentRecord, OptionRecord, Record, SeatRecord, Signer, BUILD};
use crate::owner::{self, OwnerSeat};
use crate::rooms::{Occupant, Started};

/// How long things take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Pause after each season, for watchers.
    pub season: Duration,
    /// A player seat's moment window while its player watches (Red Phone).
    pub player: Duration,
    /// A player seat's moment window when nobody watches.
    pub player_unwatched: Duration,
    /// A house seat's deadline for its model call.
    pub house: Duration,
    /// Red Phone: the player's time to pick, from the draft's arrival.
    pub pick: Duration,
    /// Red Phone: time after the pick clock for the agent to apply a call.
    pub apply: Duration,
    /// Red Phone: the deadline after an order that follows a draft.
    pub reorder: Duration,
    /// Red Phone: no window outlasts this, from its opening.
    pub cap: Duration,
}

impl Pace {
    /// Live rooms: about five minutes a match.
    pub const LIVE: Pace = Pace {
        season: Duration::from_secs(4),
        player: Duration::from_secs(90),
        player_unwatched: Duration::from_secs(60),
        house: Duration::from_secs(15),
        pick: Duration::from_secs(25),
        apply: Duration::from_secs(10),
        reorder: Duration::from_secs(30),
        cap: Duration::from_secs(120),
    };

    /// Seconds-scale timings for local end-to-end runs and examples.
    pub const FAST: Pace = Pace {
        season: Duration::from_millis(20),
        player: Duration::from_secs(3),
        player_unwatched: Duration::from_secs(3),
        house: Duration::from_millis(500),
        pick: Duration::from_secs(2),
        apply: Duration::from_millis(500),
        reorder: Duration::from_secs(1),
        cap: Duration::from_secs(4),
    };
}

enum Ctl {
    Player,
    House(Persona, Arc<Mutex<harness::Seat>>),
}

/// Everything a match needs to start.
#[derive(Clone)]
pub struct Setup {
    /// The room that started.
    pub started: Started,
    /// Its map.
    pub map: Arc<Map>,
    /// Rules constants.
    pub tuning: Arc<Tuning>,
    /// House model calls.
    pub house: Arc<dyn House>,
    /// Log signer.
    pub signer: Arc<Signer>,
    /// Timings.
    pub pace: Pace,
    /// Where the match's snapshot goes after every season, so it survives a
    /// restart. `None` keeps it in memory only.
    pub journal: Option<Journal>,
}

fn pledge(key: &str) -> Option<Pledge> {
    match key {
        "keep_every_pact" => Some(Pledge::KeepEveryPact),
        "never_declare_war" => Some(Pledge::NeverDeclareWar),
        _ => key
            .strip_prefix("no_region_below_W")
            .and_then(|w| w.parse::<u8>().ok())
            .map(|wellbeing| Pledge::NoRegionBelow { wellbeing }),
    }
}

struct Actor {
    m: Match,
    h: Handle,
    ctl: Vec<Ctl>,
    setup: Setup,
    statements: BTreeMap<SeatId, String>,
    recent: Vec<SeasonEvent>,
    moments: Vec<MomentRecord>,
    k: u32,
    ck: Arc<Mutex<Checkpoint>>,
    /// Red Phone calls from the round that just closed, by bloc.
    calls: BTreeMap<usize, CallRecord>,
    /// The latest "what your call did" line per player bloc: (season, line).
    last_call: BTreeMap<usize, (u32, String)>,
    /// A round to carry on first, from the process that handed the match over.
    frozen: Option<FrozenRound>,
    /// Becomes true when the server hands its matches to the next process.
    drain: Option<watch::Receiver<bool>>,
}

/// Extra time a carried-on window gets, for agents to find the new process.
pub const RESUME_GRACE: Duration = Duration::from_secs(10);

/// Wait until a drain starts; never, without a journal.
async fn drained(rx: Option<watch::Receiver<bool>>) {
    let Some(mut rx) = rx else {
        return std::future::pending().await;
    };
    while !*rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            return std::future::pending().await;
        }
    }
}

/// The source names a frozen house answer carries.
fn source(s: &str) -> &'static str {
    match s {
        "model" => "model",
        "scripted" => "scripted",
        "failed" => "failed",
        "player" => "player",
        _ => "deadline",
    }
}

/// The call a closed window recorded.
fn call_of(o: &Open) -> CallRecord {
    let d = o.draft.clone().unwrap_or(mandate_types::Draft {
        options: vec![],
        brief: String::new(),
        confidence: 0,
    });
    let c = o.commander.clone();
    let (kind, pick, order) = match &c {
        Some(Commander { pick: Some(i), .. }) => ("pick", Some(*i), String::new()),
        Some(Commander { order: Some(t), .. }) => ("order", None, t.clone()),
        _ => ("none", None, String::new()),
    };
    CallRecord {
        kind: kind.into(),
        pick,
        order,
        at_secs: c.map(|c| c.at_secs),
        brief: d.brief,
        confidence: d.confidence,
        options: d
            .options
            .iter()
            .zip(&o.options)
            .map(|(x, plan)| OptionRecord {
                label: x.label.clone(),
                pitch: x.pitch.clone(),
                plan: plan.clone(),
            })
            .collect(),
    }
}

/// The line a player's view shows after the call played.
fn call_line(c: &CallRecord) -> String {
    match c.kind.as_str() {
        "pick" => {
            let label = c
                .pick
                .and_then(|i| c.options.get(i as usize))
                .map(|o| o.label.as_str())
                .unwrap_or("");
            format!("Your call: {label}")
        }
        "order" => format!("Your order: {}", c.order),
        _ => "No answer: your agent's plan stood".into(),
    }
}

/// Times a crashed match is rebuilt from its last season before it is ended.
pub const MAX_RESTARTS: u32 = 3;

/// What survives a crash or a restart: the state at the end of the last season.
#[derive(Debug, Clone, Default)]
struct Checkpoint {
    log: Option<MatchLog>,
    moments: Vec<MomentRecord>,
    statements: BTreeMap<SeatId, String>,
    k: u32,
    budgets: BTreeMap<u8, SeatBudget>,
    last_call: BTreeMap<u8, (u32, String)>,
}

/// Most engine events kept for digests.
const RECENT: usize = 256;

/// Rebuild a match by replaying its own engine log, and the recent engine
/// events digests quote. Pure and deterministic.
fn restore(setup: &Setup, log: &MatchLog) -> Result<(Match, Vec<SeasonEvent>)> {
    let st = &setup.started;
    let mut m = Match::new(
        setup.map.clone(),
        setup.tuning.clone(),
        st.seed,
        st.seats.len(),
    )?;
    let mut recent = Vec::new();
    let mut inputs = log.inputs.iter().peekable();
    for season in 0..log.hashes.len() as u32 {
        while let Some(li) = inputs.next_if(|li| li.season == season) {
            m.apply(li.bloc as usize, li.input.clone())?;
        }
        recent.extend(m.step()?);
        let cut = recent.len().saturating_sub(RECENT);
        recent.drain(..cut);
    }
    // Inputs of a season not yet played (a moment in progress).
    for li in inputs {
        m.apply(li.bloc as usize, li.input.clone())?;
    }
    if m.log().hashes != log.hashes {
        return Err(mandate_types::Error::Invalid(
            "saved log does not replay".into(),
        ));
    }
    Ok((m, recent))
}

fn build(setup: &Setup, h: &Handle, ck: &Checkpoint) -> Result<Actor> {
    let st = &setup.started;
    let (mut m, recent) = match &ck.log {
        Some(log) => restore(setup, log)?,
        None => (
            Match::new(
                setup.map.clone(),
                setup.tuning.clone(),
                st.seed,
                st.seats.len(),
            )?,
            Vec::new(),
        ),
    };
    let mut ctl = Vec::new();
    for (b, o) in st.seats.iter().enumerate() {
        ctl.push(match o {
            Occupant::Player(_, c) => {
                if let (Some(c), None) = (c, &ck.log) {
                    let pledges = c.pledges.iter().filter_map(|k| pledge(k)).collect();
                    m.set_charter(
                        b,
                        Charter {
                            pledges,
                            risk: c.risk,
                        },
                    )?;
                }
                Ctl::Player
            }
            Occupant::House(p) => {
                let mut s = house::seat(*p);
                if let Some(b) = ck.budgets.get(&(b as u8)) {
                    s.budget = *b;
                }
                Ctl::House(*p, Arc::new(Mutex::new(s)))
            }
        });
    }
    Ok(Actor {
        m,
        h: h.clone(),
        ctl,
        setup: setup.clone(),
        statements: ck.statements.clone(),
        recent,
        moments: ck.moments.clone(),
        k: ck.k,
        ck: Arc::new(Mutex::new(ck.clone())),
        calls: BTreeMap::new(),
        last_call: ck
            .last_call
            .iter()
            .map(|(b, l)| (*b as usize, l.clone()))
            .collect(),
        frozen: None,
        drain: setup.journal.as_ref().map(Journal::draining),
    })
}

/// Start a match on the current tokio runtime and return its handle. A
/// supervisor rebuilds the match from its last season if the actor panics.
pub fn spawn(setup: Setup) -> Result<Handle> {
    let (h, actor) = start(&setup, &Checkpoint::default(), Vec::new(), BTreeMap::new())?;
    h.lock().push(Event::MatchStarting(
        setup.started.id.clone(),
        setup.started.starts_at,
    ));
    actor.save();
    tokio::spawn(supervise(setup, h.clone(), actor));
    Ok(h)
}

/// Carry on a match saved by another process (or before a crash), from its
/// last season, with the same seats, events and cursors. `setup.started` must
/// be the saved room.
pub fn resume(setup: Setup, saved: Saved) -> Result<Handle> {
    if saved.started != setup.started {
        return Err(mandate_types::Error::Invalid(
            "snapshot is another room".into(),
        ));
    }
    let ck = Checkpoint {
        log: saved.log,
        moments: saved.moments,
        statements: saved.statements,
        k: saved.k,
        budgets: saved.budgets,
        last_call: saved.last_call,
    };
    let (h, mut actor) = start(&setup, &ck, saved.events, saved.directives)?;
    let mut round = saved.round;
    if let Some(r) = &mut round {
        // Open the carried windows now, so the first call after start finds them.
        let at = Instant::now() + RESUME_GRACE;
        let mut l = h.lock();
        for (b, fz) in std::mem::take(&mut r.open) {
            let o = Open::thaw(fz, at, setup.pace);
            l.push(Event::MomentExtended(
                setup.started.id.clone(),
                seat(b as usize),
                o.deadline_ms(),
            ));
            l.open.insert(seat(b as usize), o);
        }
    }
    actor.frozen = round;
    tokio::spawn(supervise(setup, h.clone(), actor));
    Ok(h)
}

fn start(
    setup: &Setup,
    ck: &Checkpoint,
    events: Vec<Event>,
    directives: BTreeMap<SeatId, String>,
) -> Result<(Handle, Actor)> {
    let st = &setup.started;
    let players = st
        .seats
        .iter()
        .enumerate()
        .filter_map(|(b, o)| match o {
            Occupant::Player(p, _) => Some((p.clone(), seat(b))),
            Occupant::House(_) => None,
        })
        .collect();
    let blank = Handle::new(
        MatchState {
            id: st.id.clone(),
            country: st.country.clone(),
            season: Season(0),
            seats: vec![],
            owners: vec![],
            seasons: setup.tuning.seasons,
            ended: false,
            winner: None,
            path: None,
            blocs: vec![],
        },
        players,
    );
    let actor = build(setup, &blank, ck)?;
    let h = blank;
    {
        let mut l = h.lock();
        l.state = snapshot(&actor.m, &st.id, st, setup.tuning.seasons);
        l.events = events;
        l.directives = directives;
        for (b, o) in st.seats.iter().enumerate() {
            let Occupant::Player(_, charter) = o else {
                continue;
            };
            let mut os = OwnerSeat::new(charter.as_ref());
            if let Some(bs) = actor.m.state().blocs.get(b) {
                os.policy = owner::policy_view(&actor.m, &bs.policy);
                os.pledges = owner::pledges(&actor.m, b);
            }
            if let Some(r) = ck
                .moments
                .iter()
                .rev()
                .find(|r| r.seat == seat(b) && !r.reason.is_empty())
            {
                os.reason = r.reason.clone();
            }
            l.owner.insert(seat(b), os);
        }
    }
    Ok((h, actor))
}

async fn supervise(setup: Setup, h: Handle, mut actor: Actor) {
    let mut restarts = 0;
    loop {
        let ck = actor.ck.clone();
        match tokio::spawn(actor.run()).await {
            Ok(()) => return,
            Err(_) => {
                h.lock().open.clear();
                let saved = ck.lock().unwrap_or_else(|e| e.into_inner()).clone();
                restarts += 1;
                let Ok(next) = build(&setup, &h, &saved) else {
                    h.lock().push(Event::MatchEnded(setup.started.id.clone()));
                    return;
                };
                if restarts > MAX_RESTARTS {
                    // Give up and end the match with the log so far, so nobody waits forever.
                    next.finish();
                    return;
                }
                actor = next;
            }
        }
    }
}

/// A seat's public identity: who controls it, its agent name or persona.
#[derive(Debug, Clone)]
struct SeatMeta {
    kind: SeatKind,
    agent: Option<String>,
    persona: Option<String>,
}

impl SeatMeta {
    /// The civilization name shown beside the seat.
    fn civ(&self) -> Option<String> {
        self.agent.clone().or_else(|| self.persona.clone())
    }
}

/// "Industrialist" for a persona key such as `industrialist`.
fn persona_word(key: &str) -> Option<String> {
    Persona::ALL
        .iter()
        .find(|p| p.key() == key)
        .map(|p| p.name().trim_start_matches("The ").to_owned())
}

fn metas(st: &Started) -> Vec<SeatMeta> {
    st.seats
        .iter()
        .map(|o| match o {
            Occupant::Player(_, c) => SeatMeta {
                kind: SeatKind::PlayerMcp,
                agent: c.as_ref().map(|c| c.civ.clone()).filter(|c| !c.is_empty()),
                persona: None,
            },
            Occupant::House(p) => SeatMeta {
                kind: SeatKind::House,
                agent: None,
                persona: persona_word(p.key()),
            },
        })
        .collect()
}

fn snapshot(m: &Match, id: &mandate_types::MatchId, st: &Started, seasons: u32) -> MatchState {
    MatchState {
        country: st.country.clone(),
        ..snapshot_of(m, id, &metas(st), seasons)
    }
}

/// The public state of an ended match after each season (index 0 is after
/// season 1), rebuilt from its signed record, for replays on the watch page.
/// Each season's hash is checked against the log.
pub fn season_states(r: &Record, map: Arc<Map>, tuning: Arc<Tuning>) -> Result<Vec<MatchState>> {
    let log = &r.engine;
    if log.map_id != map.id || r.seats.len() != log.blocs as usize {
        return Err(Error::Invalid(
            "log does not match this map or seats".into(),
        ));
    }
    let tuning = r.tuning.clone().map(Arc::new).unwrap_or(tuning);
    if log.hashes.len() > tuning.seasons as usize {
        return Err(Error::Invalid("log has more seasons than its rules".into()));
    }
    let kinds: Vec<SeatMeta> = r
        .seats
        .iter()
        .map(|s| SeatMeta {
            kind: s.kind,
            agent: match s.kind {
                SeatKind::PlayerMcp => s.civ.clone(),
                _ => None,
            },
            persona: s.persona.as_deref().and_then(persona_word),
        })
        .collect();
    let seasons = tuning.seasons;
    let mut m = Match::new(map, tuning, log.seed, log.blocs as usize)?;
    let mut inputs = log.inputs.iter().peekable();
    let mut out = Vec::with_capacity(log.hashes.len());
    for (season, &want) in log.hashes.iter().enumerate() {
        while let Some(li) = inputs.next_if(|li| li.season as usize == season) {
            m.apply(li.bloc as usize, li.input.clone())?;
        }
        m.step()?;
        if m.state().hash() != want {
            return Err(Error::Invalid(format!("season {} diverged", season + 1)));
        }
        out.push(MatchState {
            country: r.country.clone(),
            ..snapshot_of(&m, &r.match_id, &kinds, seasons)
        });
    }
    Ok(out)
}

fn snapshot_of(
    m: &Match,
    id: &mandate_types::MatchId,
    kinds: &[SeatMeta],
    seasons: u32,
) -> MatchState {
    let n = kinds.len();
    let ended = m.is_over();
    let (winner, path) = match (ended, m.outcome()) {
        (false, _) => (None, None),
        (true, Some(o)) => (
            Some(seat(o.winner as usize)),
            serde_json::to_value(o.path)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned)),
        ),
        (true, None) => (
            m.standings()
                .iter()
                .find(|s| s.place == 1)
                .map(|s| seat(s.bloc as usize)),
            Some("score".to_owned()),
        ),
    };
    MatchState {
        seasons,
        ended,
        winner,
        path,
        id: id.clone(),
        country: String::new(),
        season: Season(m.state().season),
        seats: kinds
            .iter()
            .enumerate()
            .map(|(b, k)| (seat(b), k.kind, k.civ()))
            .collect(),
        owners: m
            .state()
            .regions
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    m.map().regions[i].id.clone(),
                    ((r.owner as usize) < n).then(|| seat(r.owner as usize)),
                )
            })
            .collect(),
        blocs: public_blocs(m, kinds),
    }
}

fn permille(x: mandate_engine::Fx) -> u16 {
    (x.to_f64().clamp(0.0, 1.0) * 1000.0).round() as u16
}

fn public_blocs(m: &Match, meta: &[SeatMeta]) -> Vec<PublicBloc> {
    let s = m.state();
    let n = s.blocs.len();
    let region = |i: u16| m.map().regions[i as usize].id.clone();
    let standings = m.standings();
    let total = s.regions.len().max(1);
    (0..n)
        .map(|b| {
            let st = standings.iter().find(|x| x.bloc as usize == b);
            let bl = &s.blocs[b];
            let held = s.regions.iter().filter(|r| r.owner as usize == b).count();
            let me = meta.get(b);
            PublicBloc {
                seat: seat(b),
                name: m.bloc_name(b).to_owned(),
                place: st.map_or(0, |x| x.place),
                score: st.map_or(0, |x| x.score.to_f64().round() as i64),
                capital: region(bl.capital),
                home_capital: region(bl.home_capital),
                progress: m.progress(b).map(permille),
                stages: bl.stages,
                prosperity_streak: bl.prosperity_streak,
                renown: bl.renown.to_f64().round() as i64,
                alive: bl.alive,
                at_war: (0..n)
                    .filter(|&o| bl.at_war & (1 << o) != 0)
                    .map(seat)
                    .collect(),
                kind: me.map_or(SeatKind::House, |x| x.kind),
                agent: me.and_then(|x| x.agent.clone()),
                persona: me.and_then(|x| x.persona.clone()),
                capital_name: m.map().regions[bl.capital as usize].name.clone(),
                regions: held as u32,
                land_pct: (held * 100 / total) as u8,
            }
        })
        .collect()
}

/// Most hazards published per season.
const MAX_SHOCKS: usize = 2;

/// The public part of engine events, for the watch page. `pending` is the offer
/// list before the events ran, so an answer can name its offer.
pub(crate) fn happenings(
    m: &Match,
    ev: &[SeasonEvent],
    pending: &[mandate_engine::diplomacy::Pending],
    pacts: &[mandate_engine::diplomacy::Pact],
) -> Vec<Happening> {
    let n = m.state().blocs.len();
    let region = |i: u16| m.map().regions.get(i as usize).map(|r| r.id.clone());
    let who = |b: u8| ((b as usize) < n).then(|| seat(b as usize));
    let name = |v: serde_json::Value| -> String {
        match v {
            serde_json::Value::String(s) => s,
            serde_json::Value::Object(o) => o
                .get("type")
                .and_then(|t| t.as_str())
                .unwrap_or_default()
                .to_owned(),
            _ => String::new(),
        }
    };
    let kind =
        |o: &mandate_engine::diplomacy::Offer| name(serde_json::to_value(o).unwrap_or_default());
    // Hazards hit most seasons somewhere; watchers get the worst two.
    let mut losses: Vec<i64> = ev
        .iter()
        .filter_map(|e| match e {
            SeasonEvent::Shock { loss, .. } => Some(loss.0),
            _ => None,
        })
        .collect();
    losses.sort_unstable_by(|a, b| b.cmp(a));
    let worst = losses.get(MAX_SHOCKS - 1).copied().unwrap_or(i64::MIN);
    let mut shocks = 0;
    let mut made: Vec<mandate_engine::diplomacy::Pending> = Vec::new();
    ev.iter()
        .filter_map(|e| {
            Some(match e {
                SeasonEvent::WarDeclared { bloc, target } => Happening::War {
                    by: who(*bloc)?,
                    on: who(*target)?,
                },
                SeasonEvent::OfferMade {
                    id,
                    from,
                    to,
                    offer,
                } => {
                    made.push(mandate_engine::diplomacy::Pending {
                        id: *id,
                        from: *from,
                        to: *to,
                        offer: offer.clone(),
                    });
                    Happening::Offer {
                        id: *id,
                        from: who(*from)?,
                        to: who(*to)?,
                        kind: kind(offer),
                    }
                }
                SeasonEvent::OfferAnswered {
                    id,
                    accepted,
                    applied,
                } => {
                    let p = pending.iter().chain(made.iter()).find(|p| p.id == *id)?;
                    Happening::Answer {
                        id: *id,
                        from: who(p.from)?,
                        to: who(p.to)?,
                        kind: kind(&p.offer),
                        accepted: *accepted && *applied,
                    }
                }
                SeasonEvent::PactBroken { bloc, pact } => {
                    let p = pacts.iter().find(|p| p.id == *pact)?;
                    let other = if p.a == *bloc { p.b } else { p.a };
                    Happening::PactBroken {
                        by: who(*bloc)?,
                        with: who(other)?,
                        kind: name(serde_json::to_value(p.kind).unwrap_or_default()),
                    }
                }
                SeasonEvent::Ceded {
                    region: r,
                    from,
                    to,
                } => Happening::Ceded {
                    territory: region(*r)?,
                    from: who(*from)?,
                    to: who(*to)?,
                },
                SeasonEvent::Shock {
                    region: r,
                    hazard,
                    loss,
                    avoided,
                } => {
                    if loss.0 < worst || shocks >= MAX_SHOCKS {
                        return None;
                    }
                    shocks += 1;
                    let total = (loss.to_f64() + avoided.to_f64()).max(1e-9);
                    Happening::Shock {
                        territory: region(*r)?,
                        hazard: name(serde_json::to_value(hazard).unwrap_or_default())
                            .to_lowercase(),
                        avoided_permille: ((avoided.to_f64() / total).clamp(0.0, 1.0) * 1000.0)
                            .round() as u16,
                    }
                }
                SeasonEvent::Assault {
                    bloc,
                    from,
                    region: r,
                    won,
                    ..
                } => Happening::Assault {
                    by: who(*bloc)?,
                    from: region(*from)?,
                    to: region(*r)?,
                    won: *won,
                },
                _ => return None,
            })
        })
        .collect()
}

type Played = (usize, Option<Answer>, &'static str, u64);

impl Actor {
    /// The state at the end of the season just played.
    fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            log: Some(self.m.log().clone()),
            moments: self.moments.clone(),
            statements: self.statements.clone(),
            k: self.k,
            budgets: self
                .ctl
                .iter()
                .enumerate()
                .filter_map(|(b, c)| match c {
                    Ctl::House(_, s) => {
                        Some((b as u8, s.lock().unwrap_or_else(|e| e.into_inner()).budget))
                    }
                    Ctl::Player => None,
                })
                .collect(),
            last_call: self
                .last_call
                .iter()
                .map(|(b, l)| (*b as u8, l.clone()))
                .collect(),
        }
    }

    /// Queue this season's snapshot for the journal, if there is one.
    fn save(&self) {
        self.save_with(None);
    }

    /// Stop here for a handover: save, with the round cut short if any, and
    /// tell callers to try again on the next process.
    fn hand_over(&self, round: Option<FrozenRound>) {
        self.save_with(round);
        self.h.lock().moved = true;
    }

    fn save_with(&self, round: Option<FrozenRound>) {
        let Some(j) = &self.setup.journal else {
            return;
        };
        let ck = self.checkpoint();
        let (events, directives) = {
            let l = self.h.lock();
            (l.events.clone(), l.directives.clone())
        };
        let saved = Saved {
            v: SAVED_VERSION,
            started: self.setup.started.clone(),
            log: ck.log,
            moments: ck.moments,
            statements: ck.statements,
            k: ck.k,
            budgets: ck.budgets,
            last_call: ck.last_call,
            directives,
            events,
            round,
        };
        match seal(&self.setup.signer, &saved) {
            Ok(s) => j.put(&saved.started.id, s),
            Err(e) => eprintln!("moe-server: match {} not saved: {e}", saved.started.id.0),
        }
    }

    /// Push the public part of moment events to watchers, dated to the coming season.
    fn publish(
        &self,
        ev: &[SeasonEvent],
        pending: &[mandate_engine::diplomacy::Pending],
        pacts: &[mandate_engine::diplomacy::Pact],
    ) {
        let news = happenings(&self.m, ev, pending, pacts);
        if news.is_empty() {
            return;
        }
        let (id, season) = (self.h.id(), Season(self.m.state().season));
        let mut l = self.h.lock();
        let l = &mut *l;
        let owners: Vec<u8> = self.m.state().regions.iter().map(|r| r.owner).collect();
        let blocs = self.m.state().blocs.len();
        for (s, o) in l.owner.iter_mut() {
            if let Some(b) = bridge::bloc(s, blocs) {
                owner::season_alerts(o, b, season.0 + 1, &self.m, &l.state, &news, &owners);
            }
        }
        for n in news {
            l.push(Event::Happened(id.clone(), season, n));
        }
    }

    async fn run(mut self) {
        let id = self.h.id();
        let mut carry = self.frozen.take();
        while !self.m.is_over() {
            let played = match carry.take() {
                Some(f) => {
                    let due: Vec<(u8, Due)> = f.why.iter().map(|(b, d)| (*b, *d)).collect();
                    self.moment(self.k, &due, Some(f)).await
                }
                None => {
                    let due = self.m.moments_due().to_vec();
                    if due.is_empty() {
                        true
                    } else {
                        self.k += 1;
                        self.moment(self.k, &due, None).await
                    }
                }
            };
            if !played {
                return;
            }
            let season = self.m.state().season + 1;
            self.h
                .lock()
                .push(Event::SeasonStarted(id.clone(), Season(season)));
            let before: Vec<u8> = self.m.state().regions.iter().map(|r| r.owner).collect();
            let (pending, pacts) = (self.m.state().pending.clone(), self.m.state().pacts.clone());
            let Ok(ev) = self.m.step() else { break };
            let news = happenings(&self.m, &ev, &pending, &pacts);
            self.recent.extend(ev);
            let cut = self.recent.len().saturating_sub(RECENT);
            self.recent.drain(..cut);
            let snap = snapshot(&self.m, &id, &self.setup.started, self.setup.tuning.seasons);
            {
                let mut l = self.h.lock();
                for n in news.iter().cloned() {
                    l.push(Event::Happened(id.clone(), Season(season), n));
                }
                for (i, r) in self.m.state().regions.iter().enumerate() {
                    if r.owner != before[i] {
                        l.push(Event::TerritoryChanged(
                            id.clone(),
                            snap.owners[i].0.clone(),
                            snap.owners[i].1.clone(),
                        ));
                    }
                }
                l.state = snap;
                let l = &mut *l;
                let blocs = self.m.state().blocs.len();
                for (s, o) in l.owner.iter_mut() {
                    let Some(b) = bridge::bloc(s, blocs) else {
                        continue;
                    };
                    owner::season_alerts(o, b, season, &self.m, &l.state, &news, &before);
                    o.policy = owner::policy_view(&self.m, &self.m.state().blocs[b].policy);
                    o.pledges = owner::pledges(&self.m, b);
                }
            }
            *self.ck.lock().unwrap_or_else(|e| e.into_inner()) = self.checkpoint();
            self.save();
            tokio::select! {
                _ = sleep(self.setup.pace.season) => {}
                _ = drained(self.drain.clone()) => return self.hand_over(None),
            }
        }
        self.finish();
    }

    /// Play one moment; `carry` is a round frozen by the previous process.
    /// False when the match was handed over mid moment.
    async fn moment(&mut self, k: u32, due: &[(u8, Due)], carry: Option<FrozenRound>) -> bool {
        let why: BTreeMap<usize, Due> = due.iter().map(|(b, d)| (*b as usize, *d)).collect();
        let id = format!("m{k}");
        let (propose, respond) = match carry {
            Some(f) if f.kind == MomentKind::Respond => (None, Some(f)),
            other => (Some(other), None),
        };
        let proposed = match propose {
            Some(c) => match self.round(MomentKind::Propose, &id, &why, &why, c).await {
                Some(r) => r,
                None => return false,
            },
            None => Vec::new(),
        };
        for (b, a, source, cost) in proposed {
            let p = match a {
                Some(Answer::Propose(p)) => *p,
                _ => ValidPropose {
                    policy: None,
                    offers: vec![],
                    statement: String::new(),
                    reason: String::new(),
                },
            };
            let (pending, pacts) = (self.m.state().pending.clone(), self.m.state().pacts.clone());
            let mut ev = Vec::new();
            bridge::apply_propose_ev(&mut self.m, b, &p, &mut ev);
            self.publish(&ev, &pending, &pacts);
            if !p.statement.is_empty() {
                self.statements.insert(seat(b), p.statement.clone());
                let mid = self.h.id();
                self.h
                    .lock()
                    .push(Event::Statement(mid, seat(b), p.statement.clone()));
            }
            let call = self.calls.remove(&b);
            if let Some(c) = &call {
                self.last_call
                    .insert(b, (self.m.state().season, call_line(c)));
            }
            self.moments.push(MomentRecord {
                season: self.m.state().season,
                seat: seat(b),
                source: source.into(),
                statement: p.statement,
                cost_micros: cost,
                round: "propose".into(),
                reason: p.reason,
                call,
            });
            if let Some(r) = self.moments.last().map(|r| r.reason.clone()) {
                if let Some(o) = self.h.lock().owner.get_mut(&seat(b)) {
                    if !r.is_empty() {
                        o.reason = r;
                    }
                }
            }
        }
        let s = self.m.state();
        let offered: BTreeMap<usize, Due> = match &respond {
            Some(f) => f.blocs.iter().map(|(b, d)| (*b as usize, *d)).collect(),
            None => (0..s.blocs.len())
                .filter(|&b| s.blocs[b].alive && s.pending.iter().any(|p| p.to as usize == b))
                .map(|b| (b, why.get(&b).copied().unwrap_or(Due::Scheduled)))
                .collect(),
        };
        if offered.is_empty() {
            return true;
        }
        let Some(responded) = self
            .round(MomentKind::Respond, &id, &offered, &why, respond)
            .await
        else {
            return false;
        };
        for (b, a, source, cost) in responded {
            if let Some(Answer::Respond(r)) = &a {
                let (pending, pacts) =
                    (self.m.state().pending.clone(), self.m.state().pacts.clone());
                let mut ev = Vec::new();
                bridge::apply_respond_ev(&mut self.m, b, r, &mut ev);
                self.publish(&ev, &pending, &pacts);
            }
            self.moments.push(MomentRecord {
                season: self.m.state().season,
                seat: seat(b),
                source: source.into(),
                statement: String::new(),
                cost_micros: cost,
                round: "respond".into(),
                reason: String::new(),
                call: None,
            });
        }
        true
    }

    /// Open one round for `blocs` (or carry on a frozen one), wait for
    /// answers or deadlines, and return what each seat decided, in seat
    /// order. `None` when a drain froze the round and handed the match over.
    async fn round(
        &mut self,
        kind: MomentKind,
        id: &str,
        blocs: &BTreeMap<usize, Due>,
        why: &BTreeMap<usize, Due>,
        carry: Option<FrozenRound>,
    ) -> Option<Vec<Played>> {
        let pace = self.setup.pace;
        let (start, mid) = (Instant::now(), self.h.id());
        let mut tasks = Vec::new();
        let mut out: BTreeMap<usize, Played> = BTreeMap::new();
        let carried = carry.is_some();
        if let Some(f) = carry {
            // Its windows were opened again by `resume`.
            for (b, (a, src, cost)) in f.house {
                out.insert(b as usize, (b as usize, a, source(&src), cost));
            }
        }
        for (&b, &due) in blocs.iter().filter(|_| !carried) {
            let ctx = bridge::context(&self.m, b, id);
            let directive = self.h.lock().directives.remove(&seat(b));
            let d = digest(&self.m, b, due, &self.statements, &self.recent, directive);
            match &self.ctl[b] {
                Ctl::Player => {
                    let watched = self.h.watched(&seat(b));
                    let moment = Moment {
                        match_id: mid.clone(),
                        seat: seat(b),
                        season: Season(self.m.state().season),
                        kind,
                        deadline_secs: if watched {
                            pace.player.as_secs() as u32
                        } else {
                            pace.player_unwatched.as_secs() as u32
                        },
                    };
                    let mut view = serde_json::json!({ "context": ctx, "digest": d });
                    if let Some((season, line)) = self.last_call.get(&b) {
                        view["last_call"] = serde_json::json!({ "season": season, "line": line });
                    }
                    let view = view.to_string();
                    let mut l = self.h.lock();
                    l.push(Event::MomentOpened(moment.clone()));
                    l.open
                        .insert(seat(b), Open::new(moment, ctx, view, start, pace, watched));
                }
                Ctl::House(p, s) => {
                    let model = self.setup.house.model(&mid, &seat(b), *p);
                    let fund = self.setup.house.fund_left();
                    let s = s.clone();
                    tasks.push((
                        b,
                        tokio::task::spawn_blocking(move || play(kind, &s, model, &ctx, &d, fund)),
                    ));
                }
            }
        }
        let done = tokio::select! {
            _ = self.wait_players() => true,
            _ = drained(self.drain.clone()) => false,
        };
        // House calls already made are waited for and kept, even in a drain,
        // so no call is paid for twice.
        for (b, t) in tasks {
            let r = match timeout_at(start + pace.house, t).await {
                Ok(Ok((a, src, cost))) => (b, Some(a), src, cost),
                _ => (b, None, "deadline", 0),
            };
            out.insert(b, r);
        }
        if !done {
            let now = Instant::now();
            let open = {
                let mut l = self.h.lock();
                blocs
                    .keys()
                    .filter_map(|&b| l.open.remove(&seat(b)).map(|o| (b as u8, o.freeze(now))))
                    .collect()
            };
            let narrow = |m: &BTreeMap<usize, Due>| m.iter().map(|(b, d)| (*b as u8, *d)).collect();
            self.hand_over(Some(FrozenRound {
                kind,
                why: narrow(why),
                blocs: narrow(blocs),
                open,
                house: out
                    .into_values()
                    .map(|(b, a, src, cost)| (b as u8, (a, src.to_owned(), cost)))
                    .collect(),
            }));
            return None;
        }
        let mut l = self.h.lock();
        for &b in blocs.keys() {
            if let Some(o) = l.open.remove(&seat(b)) {
                let a = o.decided();
                let src = if a.is_some() { "player" } else { "deadline" };
                if o.draft.is_some() {
                    self.calls.insert(b, call_of(&o));
                }
                out.insert(b, (b, a, src, 0));
            }
            l.push(Event::MomentClosed(mid.clone(), seat(b)));
        }
        Some(out.into_values().collect())
    }

    /// Wait until every open window is done: answered and settled, or past
    /// its (possibly extended) deadline. Wakes on any answer, or at the next
    /// instant a window could change state.
    async fn wait_players(&self) {
        loop {
            let notified = self.h.answered.notified();
            let now = Instant::now();
            let next = {
                let l = self.h.lock();
                l.open
                    .values()
                    .filter(|o| !o.done(now))
                    .map(|o| o.next_check(now))
                    .min()
            };
            let Some(next) = next else { return };
            tokio::select! {
                _ = notified => {}
                _ = sleep_until(next) => {}
            }
        }
    }

    fn finish(self) {
        let st = &self.setup.started;
        let seats = self
            .ctl
            .iter()
            .enumerate()
            .map(|(b, c)| SeatRecord {
                seat: seat(b),
                kind: if matches!(c, Ctl::Player) {
                    SeatKind::PlayerMcp
                } else {
                    SeatKind::House
                },
                persona: match c {
                    Ctl::House(p, _) => Some(p.key().into()),
                    Ctl::Player => None,
                },
                player: match &st.seats[b] {
                    Occupant::Player(p, _) => Some(self.setup.signer.pseudonym(&st.id, &p.0)),
                    Occupant::House(_) => None,
                },
                civ: match &st.seats[b] {
                    Occupant::Player(_, c) => c.as_ref().map(|c| c.civ.clone()),
                    Occupant::House(p) => Some(p.name().into()),
                },
            })
            .collect();
        let record = Record {
            match_id: st.id.clone(),
            country: st.country.clone(),
            started_at: st.starts_at,
            seats,
            moments: self.moments,
            engine: self.m.log().clone(),
            build: BUILD.into(),
            tuning: Some((*self.setup.tuning).clone()),
            outcome: self.m.outcome(),
            standings: self.m.standings(),
        };
        let log = serde_json::to_string(&self.setup.signer.sign(&record)).expect("serialises");
        let links = st
            .seats
            .iter()
            .filter_map(|o| match o {
                Occupant::Player(p, _) => Some((
                    self.setup.signer.pseudonym(&st.id, &p.0),
                    self.setup.signer.player_key(&p.0),
                )),
                Occupant::House(_) => None,
            })
            .collect();
        let mut l = self.h.lock();
        l.links = links;
        l.state = snapshot(&self.m, &st.id, st, self.setup.tuning.seasons);
        l.log = Some(log);
        l.push(Event::MatchEnded(st.id.clone()));
    }
}

fn play(
    kind: MomentKind,
    s: &Mutex<harness::Seat>,
    model: Option<Box<dyn HouseModel + Send>>,
    ctx: &MomentContext,
    d: &Digest,
    fund: u64,
) -> (Answer, &'static str, u64) {
    let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
    let model = model.as_deref().map(|m| m as &dyn HouseModel);
    if kind == MomentKind::Respond {
        let r: ValidRespond = house::respond(&mut s, model, ctx, d, fund);
        return (Answer::Respond(r), "model", 0);
    }
    let r = house::propose(&mut s, model, ctx, d, fund);
    let src = match r.source {
        Source::Model => "model",
        Source::Scripted(_) => "scripted",
        Source::Failed => "failed",
    };
    (Answer::Propose(Box::new(r.propose)), src, r.cost_micros)
}
