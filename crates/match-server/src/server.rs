//! The match server: the lobby, every live and recently ended match, and the
//! [`MatchService`] the gateways call. All service calls are non-blocking.
//!
//! Memory stays bounded: house-only rooms start only while fewer than
//! `max_live` matches run, and only the newest `keep_ended`
//! ended matches stay in memory; every ended match's signed log is saved to
//! the [`LogStore`], which serves replays after that, beside a public
//! archive (final state and spectator events) that keeps watch links working.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mandate_engine::{Map, Tuning};
use mandate_social_gateway::invite::SeatAllocator;
use mandate_types::services::{MatchService, WorldStore};
use mandate_types::{
    Command, CountryShares, Draft, Era, Error, Event, JoinRequest, LiveMatch, MatchId,
    MatchInfluence, MatchState, Moment, MomentView, PlayerId, PrivateRoom, RecentMatch, Result,
    RoomInfo, RoomView, SeasonOwners, SeatFill, SeatId, SeatInfo, Ticket, World,
};

use crate::actor::{resume, season_states, spawn, Pace, Setup};
use crate::durable::{seal_rooms, Journal, SavedRooms, LOBBY_ROW, SAVED_VERSION};
use crate::house::House;
use crate::live::Handle;
use crate::log::{influence, season_owners, verify_replay, Record, SignedLog, Signer};
use crate::rooms::{lineup, Lobby, Occupant, RoomConfig};
use crate::store::{LogStore, MemoryStore};

/// Server limits and timings.
#[derive(Debug, Clone)]
pub struct Config {
    /// Rooms.
    pub rooms: RoomConfig,
    /// Match timings.
    pub pace: Pace,
    /// Most matches running at once.
    pub max_live: usize,
    /// Ended matches kept in memory for replays.
    pub keep_ended: usize,
    /// Run rooms nobody joined, with house seats only. Off by default: they
    /// spend house fund with nobody playing.
    pub run_empty: bool,
    /// Most play-now matches running at once (each player may run one).
    pub max_instant: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            rooms: RoomConfig::default(),
            pace: Pace::LIVE,
            max_live: 1_000,
            keep_ended: 500,
            run_empty: false,
            max_instant: 20,
        }
    }
}

struct Inner {
    cfg: Config,
    maps: BTreeMap<String, Arc<Map>>,
    tuning: Arc<Tuning>,
    house: Arc<dyn House>,
    signer: Arc<Signer>,
    lobby: Mutex<Lobby>,
    matches: Mutex<BTreeMap<MatchId, Handle>>,
    /// Ended matches whose logs are stored, in the order the saves finished;
    /// only these are evicted, first stored first.
    ended: Mutex<VecDeque<MatchId>>,
    /// Ended matches with a save in flight.
    saving: Mutex<BTreeSet<MatchId>>,
    /// Play-now matches and their players, while they run.
    instant: Mutex<BTreeMap<MatchId, (PlayerId, Ticket)>>,
    /// The lobby as last saved, so an unchanged lobby is not written again.
    rooms_saved: Mutex<String>,
    store: Arc<dyn LogStore>,
    /// Per-season owners of recently replayed matches, newest last. An ended
    /// match's log never changes, so each is replayed once while cached.
    owners: Mutex<VecDeque<(MatchId, Arc<Vec<SeasonOwners>>)>>,
    /// Each match in memory's public seats (names, personas) and end time,
    /// for the lobby's live board and results wire.
    shown: Mutex<BTreeMap<MatchId, Shown>>,
    /// Agent emblems by name, for room and match seats.
    looks: Mutex<Looks>,
    /// Public archives of recently watched evicted matches, newest last.
    archives: Mutex<VecDeque<(MatchId, Arc<Archive>)>>,
    /// Held while replaying, so replays use at most one core.
    replaying: Mutex<()>,
    /// Where each ended match's influence goes, if anywhere.
    world: Option<Arc<dyn WorldStore + Send + Sync>>,
    /// Where running matches' snapshots go, so they survive a restart.
    journal: Option<Journal>,
    /// Matches may be on their way here (before [`MatchServer::resume`]) or
    /// away (after [`MatchServer::drain`]): unknown ids get "try again".
    resuming: AtomicBool,
}

/// Emblems known by agent name, and names waiting to be looked up.
#[derive(Default)]
struct Looks {
    known: BTreeMap<String, Option<String>>,
    wanted: BTreeSet<String>,
    fetching: bool,
}

/// Most emblems cached before the cache starts over.
const MAX_LOOKS_KNOWN: usize = 4_096;
/// Most names waiting for a lookup.
const MAX_LOOKS_WANTED: usize = 256;

/// A match's public seats and, once its log is stored, when it ended.
struct Shown {
    country: String,
    seats: Vec<SeatInfo>,
    ended_at: Option<u64>,
}

/// Matches whose per-season owners stay cached.
const OWNERS_CACHED: usize = 64;

/// Evicted matches whose public archives stay cached.
const ARCHIVES_CACHED: usize = 16;

/// What spectators see of an ended match, kept after it leaves memory: the
/// final state and the public events (never the owner-only Red Phone ones).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Archive {
    /// Final state.
    pub state: MatchState,
    /// Public events, in order.
    pub events: Vec<Event>,
    /// The public state after each season (index 0 is after season 1).
    #[serde(default)]
    pub history: Vec<MatchState>,
}

impl Archive {
    /// The public view of a match's handle.
    pub fn of(h: &Handle) -> Archive {
        Archive {
            state: h.state(),
            events: h
                .events_since(0)
                .into_iter()
                .filter(|e| !matches!(e, Event::DraftReady(..) | Event::CommanderPicked(..)))
                .collect(),
            history: Vec::new(),
        }
    }
}

/// The server. Cheap to clone.
#[derive(Clone)]
pub struct MatchServer(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A match still playing: no log yet and no end event (a match whose
/// rebuild failed ends without a log).
fn running(h: &Handle) -> bool {
    let l = h.lock();
    l.log.is_none() && !matches!(l.events.last(), Some(Event::MatchEnded(_)))
}

/// Clears the "matches on their way" flag when resuming finishes, however it ends.
struct AtomicBoolReset<'a>(&'a AtomicBool);
impl Drop for AtomicBoolReset<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Unix seconds now.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn os_seed() -> u64 {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).expect("OS randomness");
    u64::from_le_bytes(b)
}

impl MatchServer {
    /// A server for `maps` (country id to map). Rooms open for every country in
    /// `cfg.rooms.countries` that has a map.
    pub fn new(
        mut cfg: Config,
        maps: BTreeMap<String, Arc<Map>>,
        tuning: Arc<Tuning>,
        house: Arc<dyn House>,
        signer: Arc<Signer>,
    ) -> MatchServer {
        cfg.rooms.countries.retain(|c| maps.contains_key(c));
        MatchServer(Arc::new(Inner {
            lobby: Mutex::new(Lobby::new(cfg.rooms.clone())),
            cfg,
            maps,
            tuning,
            house,
            signer,
            matches: Mutex::new(BTreeMap::new()),
            ended: Mutex::new(VecDeque::new()),
            saving: Mutex::new(BTreeSet::new()),
            instant: Mutex::new(BTreeMap::new()),
            rooms_saved: Mutex::new(String::new()),
            store: Arc::new(MemoryStore::default()),
            owners: Mutex::new(VecDeque::new()),
            archives: Mutex::new(VecDeque::new()),
            looks: Mutex::new(Looks::default()),
            shown: Mutex::new(BTreeMap::new()),
            replaying: Mutex::new(()),
            world: None,
            journal: None,
            resuming: AtomicBool::new(false),
        }))
    }

    /// Record each ended match's influence in `world` once its log is saved.
    /// Call before the server is cloned or ticked.
    pub fn with_world(mut self, world: Arc<dyn WorldStore + Send + Sync>) -> MatchServer {
        if let Some(inner) = Arc::get_mut(&mut self.0) {
            inner.world = Some(world);
        }
        self
    }

    /// Replay a saved log and record its influence (idempotent per match).
    fn record_world(&self, log: &str) -> Result<()> {
        let Some(world) = &self.0.world else {
            return Ok(());
        };
        let signed: SignedLog =
            serde_json::from_str(log).map_err(|e| Error::Invalid(format!("stored log: {e}")))?;
        let body: Record = serde_json::from_str(&signed.body)
            .map_err(|e| Error::Invalid(format!("stored log: {e}")))?;
        let map = self
            .0
            .maps
            .get(&body.country)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("map {}", body.country)))?;
        let tuning = body
            .tuning
            .clone()
            .map(Arc::new)
            .unwrap_or(self.0.tuning.clone());
        let (r, end) = {
            let _one = lock(&self.0.replaying);
            verify_replay(&signed, &self.0.signer.verifying_key(), map, tuning)?
        };
        world.record_match(&MatchInfluence {
            era: Era::at(r.started_at).id,
            influence: influence(&r, &end),
            country: r.country,
            match_id: r.match_id,
        })
    }

    /// Snapshot every running match to `journal` after each season, so a new
    /// process can [`MatchServer::resume`] them. Call before the server is
    /// cloned or ticked.
    pub fn with_journal(mut self, journal: Journal) -> MatchServer {
        if let Some(inner) = Arc::get_mut(&mut self.0) {
            inner.journal = Some(journal);
            inner.resuming = AtomicBool::new(true);
        }
        self
    }

    /// Carry on every match the journal holds, from its last season, with the
    /// same seats, events and cursors. Call once at start, before ticking.
    /// Returns the matches resumed and how many snapshots were refused
    /// (changed, another key or version, or a country with no map); refused
    /// snapshots stay in the store for an operator to look at.
    ///
    /// The store may be a blocking client (Postgres), which panics if called
    /// on a runtime worker, so it is read on the blocking pool.
    pub async fn resume(&self) -> Result<(Vec<MatchId>, usize)> {
        let s = &self.0;
        let Some(j) = s.journal.clone() else {
            return Ok((Vec::new(), 0));
        };
        let _done = AtomicBoolReset(&s.resuming);
        let signer = s.signer.clone();
        let (all, mut bad, rooms) = tokio::task::spawn_blocking(move || {
            let (all, mut bad) = j.load(&signer)?;
            let rooms = j.load_rooms(&signer).unwrap_or_else(|_| {
                bad += 1;
                None
            });
            Ok::<_, Error>((all, bad, rooms))
        })
        .await
        .map_err(|e| Error::Internal(format!("resume: {e}")))??;
        let mut out = Vec::new();
        for saved in all {
            let Some(map) = s.maps.get(&saved.started.country).cloned() else {
                bad += 1;
                continue;
            };
            let id = saved.started.id.clone();
            let shown = Shown {
                country: saved.started.country.clone(),
                seats: lineup(&saved.started),
                ended_at: None,
            };
            let setup = Setup {
                started: saved.started.clone(),
                map,
                tuning: s.tuning.clone(),
                house: s.house.clone(),
                signer: s.signer.clone(),
                pace: s.cfg.pace,
                journal: s.journal.clone(),
            };
            match resume(setup, saved) {
                Ok(h) => {
                    lock(&s.matches).insert(id.clone(), h);
                    lock(&s.shown).insert(id.clone(), shown);
                    out.push(id);
                }
                Err(_) => bad += 1,
            }
        }
        if let Some(r) = rooms {
            self.lobby().restore(r.lobby, now());
            let mut instant = lock(&s.instant);
            for (id, p, t) in r.instant {
                if out.contains(&id) {
                    instant.insert(id, (p, t));
                }
            }
        }
        Ok((out, bad))
    }

    /// Save the lobby (upcoming rooms, running play-now matches) when it
    /// changed, so a restart keeps every seat players hold.
    fn save_rooms(&self) {
        let s = &self.0;
        let Some(j) = &s.journal else {
            return;
        };
        let r = SavedRooms {
            v: SAVED_VERSION,
            lobby: self.lobby().saved(),
            instant: lock(&s.instant)
                .iter()
                .map(|(id, (p, t))| (id.clone(), p.clone(), t.clone()))
                .collect(),
        };
        let Ok(body) = serde_json::to_string(&r) else {
            return;
        };
        let mut last = lock(&s.rooms_saved);
        if *last == body {
            return;
        }
        if let Ok(sealed) = seal_rooms(&s.signer, &r) {
            j.put(&MatchId::new(LOBBY_ROW), sealed);
            *last = body;
        }
    }

    /// Keep ended matches' signed logs in `store` (Postgres in production).
    /// Call before the server is cloned or ticked.
    pub fn with_store(mut self, store: Arc<dyn LogStore>) -> MatchServer {
        if let Some(inner) = Arc::get_mut(&mut self.0) {
            inner.store = store;
        }
        self
    }

    /// Start every room whose time has come and drop the oldest ended matches.
    /// Call about once a second on a tokio runtime. Returns the matches started.
    pub fn tick(&self, now: u64) -> Vec<MatchId> {
        let s = &self.0;
        // Until this process owns the matches (or after it handed them over),
        // nothing starts here: the owner would never see it.
        if s.resuming.load(Ordering::SeqCst) {
            return Vec::new();
        }
        self.retire();
        self.fetch_looks();
        let started = lock(&s.lobby).tick(now, os_seed);
        let mut out = Vec::new();
        for st in started {
            let players = st.seats.iter().any(|o| matches!(o, Occupant::Player(..)));
            let live = lock(&s.matches).len() - lock(&s.ended).len();
            // A room with players always starts: they hold tickets for it, and
            // player rooms are bounded by players (two upcoming rooms each).
            if !players && (!s.cfg.run_empty || live >= s.cfg.max_live) {
                continue;
            }
            let Some(map) = s.maps.get(&st.country).cloned() else {
                continue;
            };
            let id = st.id.clone();
            let shown = Shown {
                country: st.country.clone(),
                seats: lineup(&st),
                ended_at: None,
            };
            let setup = Setup {
                started: st,
                map,
                tuning: s.tuning.clone(),
                house: s.house.clone(),
                signer: s.signer.clone(),
                pace: s.cfg.pace,
                journal: s.journal.clone(),
            };
            if let Ok(h) = spawn(setup) {
                lock(&s.matches).insert(id.clone(), h);
                lock(&s.shown).insert(id.clone(), shown);
                out.push(id);
            }
        }
        self.save_rooms();
        out
    }

    /// Matches running now, however they started (a room's tick or play now):
    /// spawned and not yet ended. For operations logs and metrics.
    pub fn running(&self) -> Vec<MatchId> {
        lock(&self.0.matches)
            .iter()
            .filter(|(_, h)| h.lock().log.is_none())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Start a private match for `player` at once, house agents in the other
    /// seats. One per player at a time, `max_instant` across the server. While
    /// the player's play-now match is still running, asking again hands back
    /// its ticket (with `starts_at` in the past) so the agent can rejoin it.
    fn start_now(&self, player: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        let s = &self.0;
        // Only the process that owns the matches starts one.
        if s.resuming.load(Ordering::SeqCst) {
            return Err(restarting());
        }
        let ticket = {
            let mut instant = lock(&s.instant);
            {
                let matches = lock(&s.matches);
                instant.retain(|id, _| matches.get(id).is_some_and(running));
            }
            if let Some((_, t)) = instant.values().find(|(p, _)| p == player) {
                return Ok(t.clone());
            }
            if instant.len() >= s.cfg.max_instant {
                return Err(Error::Limit(
                    "play now is busy; join a room instead, it starts within a minute".into(),
                ));
            }
            let t = self.lobby().play_now(player, req)?;
            instant.insert(t.match_id.clone(), (player.clone(), t.clone()));
            t
        };
        let now = self.lobby().now();
        self.tick(now);
        if lock(&s.matches).contains_key(&ticket.match_id) {
            Ok(ticket)
        } else {
            lock(&s.instant).remove(&ticket.match_id);
            Err(Error::NotFound("country map".into()))
        }
    }

    /// Save newly ended matches' logs off the runtime. A match joins `ended`,
    /// and may be evicted, only once its log is stored, so a replay is always
    /// served from memory or from the store. A failed save is retried next tick
    /// (unless the store refuses the log outright); until then the match counts
    /// as live, which holds back house-only rooms while the store is down.
    fn retire(&self) {
        let s = &self.0;
        let todo: Vec<(MatchId, String, Links, Archive)> = {
            let matches = lock(&s.matches);
            let ended = lock(&s.ended);
            let mut saving = lock(&s.saving);
            let mut todo = Vec::new();
            for (id, h) in matches.iter() {
                if ended.contains(id) || saving.contains(id) {
                    continue;
                }
                let (log, links) = {
                    let l = h.lock();
                    (l.log.clone(), l.links.clone())
                };
                if let Some(log) = log {
                    saving.insert(id.clone());
                    todo.push((id.clone(), log, links, Archive::of(h)));
                }
            }
            todo
        };
        for (id, log, links, mut archive) in todo {
            let me = self.clone();
            tokio::task::spawn_blocking(move || {
                // Best effort: without it the board shows the final map only.
                archive.history = me.season_states(&log).unwrap_or_default();
                let public = serde_json::to_string(&archive).unwrap_or_default();
                let saved = me.0.store.save(&id, &log).and_then(|()| {
                    match me.0.store.save_public(&id, &public) {
                        // Too large to archive: replays still work, watching ends.
                        Err(Error::Limit(_)) => Ok(()),
                        r => r,
                    }
                });
                let done = match saved {
                    Ok(()) => {
                        // Both best effort: the private link is for evals only, and a
                        // world store outage must not hold up retiring.
                        let _ = me.0.store.link(&id, &links);
                        let _ = me.record_world(&log);
                        true
                    }
                    Err(Error::Limit(_)) => true,
                    Err(_) => false,
                };
                me.saved(id, done);
            });
        }
    }

    fn saved(&self, id: MatchId, done: bool) {
        let s = &self.0;
        let mut matches = lock(&s.matches);
        let mut ended = lock(&s.ended);
        lock(&s.saving).remove(&id);
        if !done {
            return;
        }
        if let Some(x) = lock(&s.shown).get_mut(&id) {
            x.ended_at = Some(now());
        }
        // The log is stored: the running snapshot is no longer needed.
        if let Some(j) = &s.journal {
            j.remove(&id);
        }
        ended.push_back(id);
        while ended.len() > s.cfg.keep_ended {
            if let Some(old) = ended.pop_front() {
                matches.remove(&old);
                lock(&s.shown).remove(&old);
            }
        }
    }

    /// Tick forever, once a second.
    pub async fn run(self) {
        loop {
            self.tick(now());
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// The lobby, its clock set from the wall clock if it has never ticked
    /// (a play-now or join served before the first tick must not make
    /// `{country}-0-{seq}` ids, which could repeat after a restart).
    fn lobby(&self) -> MutexGuard<'_, Lobby> {
        let mut l = lock(&self.0.lobby);
        if l.now() == 0 {
            l.advance(now());
        }
        l
    }

    fn handle(&self, id: &MatchId) -> Result<Handle> {
        let h = lock(&self.0.matches).get(id).cloned();
        match h {
            Some(h) if h.lock().moved => Err(restarting()),
            Some(h) => Ok(h),
            None if self.0.resuming.load(Ordering::SeqCst) => Err(restarting()),
            None => Err(Error::NotFound("match".into())),
        }
    }

    /// The seat an owner token opens in match `id`, checked in constant time
    /// against every seat. Anything else is the same `Forbidden`.
    fn owner_seat(&self, id: &MatchId, token: &str) -> Result<usize> {
        let deny = || Error::Forbidden("owner token".into());
        if token.len() != 49 || !token.is_ascii() {
            return Err(deny());
        }
        let mut found = None;
        for b in 0..crate::bridge::SEATS.len() {
            let want = self.0.signer.owner_token(id, &crate::bridge::seat(b));
            if crate::owner::same(token, &want) {
                found = Some(b);
            }
        }
        let b = found.ok_or_else(deny)?;
        // An ended match's link lasts an hour.
        let ended = lock(&self.0.shown).get(id).and_then(|x| x.ended_at);
        if ended.is_some_and(|t| now() > t + crate::owner::AFTER_END_SECS) {
            return Err(deny());
        }
        Ok(b)
    }

    /// The owner coaching view of the seat `token` opens, as JSON. Errors:
    /// `Forbidden` for any token that does not open a player seat of a live
    /// or recently ended match; `NotFound`-free so tokens can't be probed.
    fn owner_view_of(&self, id: &MatchId, token: &str) -> Result<String> {
        let b = self.owner_seat(id, token)?;
        let deny = || Error::Forbidden("owner token".into());
        match self.handle(id) {
            Ok(h) => h.owner_view(&crate::bridge::seat(b)).ok_or_else(deny),
            Err(e @ Error::Limit(_)) => Err(e),
            Err(_) => {
                // A room still waiting to start: its charter and start time.
                let (starts_at, c) = self.lobby().held_seat(id, b).ok_or_else(deny)?;
                let charter = crate::owner::OwnerSeat::new(c.as_ref()).charter;
                Ok(serde_json::json!({
                    "seat": crate::bridge::seat(b).0,
                    "starts_at": starts_at,
                    "ended": false,
                    "charter": charter,
                    "policy": null,
                    "reason": "",
                    "moment": {"season": 0, "open": false, "deadline_ms": null},
                    "alerts": [],
                    "directive": null,
                })
                .to_string())
            }
        }
    }

    /// The owner's directive for the seat `token` opens: an order on its open
    /// moment, else a directive for its next. `Forbidden` as for the view.
    fn owner_directive_of(&self, id: &MatchId, token: &str, text: &str) -> Result<()> {
        let b = self.owner_seat(id, token)?;
        match self.handle(id) {
            Ok(h) => h.owner_directive(&crate::bridge::seat(b), text),
            Err(e @ Error::Limit(_)) => Err(e),
            Err(_) if self.lobby().held_seat(id, b).is_some() => Err(Error::Invalid(
                "the match has not started; send it once it has".into(),
            )),
            Err(_) => Err(Error::Forbidden("owner token".into())),
        }
    }

    /// Rebuild an ended match's per-season public states from its signed log,
    /// one replay at a time.
    fn season_states(&self, log: &str) -> Result<Vec<MatchState>> {
        let signed: SignedLog =
            serde_json::from_str(log).map_err(|e| Error::Invalid(format!("stored log: {e}")))?;
        let record: Record = serde_json::from_str(&signed.body)
            .map_err(|e| Error::Invalid(format!("stored log: {e}")))?;
        let map = self
            .0
            .maps
            .get(&record.country)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("map {}", record.country)))?;
        let _one = lock(&self.0.replaying);
        season_states(&record, map, self.0.tuning.clone())
    }

    /// Fill in each named seat's emblem from the world store, if there is one.
    /// Best effort: an outage leaves emblems out.
    /// Fill in each named player seat's emblem from the cache. Never blocks
    /// (service calls are non-blocking): names not cached yet are looked up
    /// in the world store on the next tick, off the runtime.
    fn emblems(&self, seats: &mut [SeatInfo]) {
        if self.0.world.is_none() {
            return;
        }
        let mut c = lock(&self.0.looks);
        for s in seats.iter_mut().filter(|s| s.kind == SeatFill::Player) {
            let Some(name) = &s.agent_name else { continue };
            match c.known.get(name) {
                Some(e) => s.emblem = e.clone(),
                None if c.wanted.len() < MAX_LOOKS_WANTED => {
                    c.wanted.insert(name.clone());
                }
                None => {}
            }
        }
    }

    /// Look up the emblems `emblems` asked for, off the runtime, one batch at a time.
    fn fetch_looks(&self) {
        let Some(world) = self.0.world.clone() else {
            return;
        };
        let names: Vec<String> = {
            let mut c = lock(&self.0.looks);
            if c.fetching || c.wanted.is_empty() {
                return;
            }
            c.fetching = true;
            std::mem::take(&mut c.wanted).into_iter().collect()
        };
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            lock(&self.0.looks).fetching = false;
            return;
        };
        let me = self.clone();
        rt.spawn_blocking(move || {
            let got = world.looks(&names);
            let mut c = lock(&me.0.looks);
            c.fetching = false;
            let Ok(looks) = got else { return };
            if c.known.len() + names.len() > MAX_LOOKS_KNOWN {
                c.known.clear();
            }
            for n in names {
                let e = looks
                    .get(&n)
                    .map(|l| l.emblem.clone())
                    .filter(|e| !e.is_empty());
                c.known.insert(n, e);
            }
        });
    }

    fn with_emblems(&self, mut v: RoomView) -> RoomView {
        self.emblems(&mut v.seats);
        v
    }

    /// A match's public seats with the regions each holds now.
    fn seats_now(&self, h: &Handle, base: &[SeatInfo]) -> (MatchState, Vec<SeatInfo>) {
        let st = h.state();
        let mut seats = base.to_vec();
        for s in &mut seats {
            let n = st
                .owners
                .iter()
                .filter(|(_, o)| o.as_ref().is_some_and(|o| o.0 == s.colour))
                .count();
            s.regions = Some(n as u32);
        }
        self.emblems(&mut seats);
        (st, seats)
    }

    /// A player's join request with their saved agent name when it names none.
    fn named(&self, player: &PlayerId, req: &JoinRequest) -> Result<JoinRequest> {
        if !req.civ.trim().is_empty() {
            return Ok(req.clone());
        }
        let saved = match &self.0.world {
            Some(w) => w.civ_of(player)?,
            None => None,
        };
        let civ = saved.ok_or_else(|| Error::Invalid("civilization name is empty".into()))?;
        Ok(JoinRequest { civ, ..req.clone() })
    }

    /// An evicted match's public archive, from the cache or the store.
    fn archived(&self, id: &MatchId) -> Result<Arc<Archive>> {
        let cached = lock(&self.0.archives)
            .iter()
            .find(|(m, _)| m == id)
            .map(|(_, a)| a.clone());
        if let Some(a) = cached {
            return Ok(a);
        }
        let json = self
            .0
            .store
            .load_public(id)?
            .ok_or_else(|| Error::NotFound("match".into()))?;
        let a: Archive = serde_json::from_str(&json)
            .map_err(|e| Error::Internal(format!("stored archive: {e}")))?;
        let a = Arc::new(a);
        let mut c = lock(&self.0.archives);
        if !c.iter().any(|(m, _)| m == id) {
            if c.len() >= ARCHIVES_CACHED {
                c.pop_front();
            }
            c.push_back((id.clone(), a.clone()));
        }
        Ok(a)
    }

    /// Hand every running match to the next process: each stops at its next
    /// safe point (an open moment is frozen with its time left; house calls
    /// in flight are waited for, so none is paid twice), saves, and answers
    /// "try again" from then on. Then the journal is flushed and closed, so
    /// this process never writes again. Returns how many matches were handed
    /// over, and whether everything was written within `timeout`.
    pub async fn drain(&self, timeout: Duration) -> (usize, bool) {
        let Some(j) = &self.0.journal else {
            return (0, true);
        };
        self.0.resuming.store(true, Ordering::SeqCst);
        j.start_drain();
        let end = tokio::time::Instant::now() + timeout;
        let live = |s: &Self| -> Vec<Handle> {
            lock(&s.0.matches)
                .values()
                .filter(|h| running(h))
                .cloned()
                .collect()
        };
        let n = live(self).len();
        while tokio::time::Instant::now() < end && live(self).iter().any(|h| !h.lock().moved) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let all = live(self).iter().all(|h| h.lock().moved);
        let left = end.saturating_duration_since(tokio::time::Instant::now());
        self.save_rooms();
        let j = j.clone();
        let flushed = tokio::task::spawn_blocking(move || j.close(left))
            .await
            .unwrap_or(false);
        (n, all && flushed)
    }
}

/// What a caller gets while a match moves between processes.
fn restarting() -> Error {
    Error::Limit("the game server is restarting; try again in a few seconds".into())
}

/// Player seats' (pseudonym, player key) pairs for the private link table.
type Links = Vec<(String, String)>;

impl MatchService for MatchServer {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        match self.handle(id) {
            Ok(h) => Ok(h.state()),
            Err(e) if self.lobby().starts_at(id).is_some() => Err(e),
            Err(e) => match self.archived(id) {
                Ok(a) => Ok(a.state.clone()),
                Err(_) if matches!(e, Error::Limit(_)) => Err(e),
                Err(a) => Err(a),
            },
        }
    }
    fn answer(&self, id: &MatchId, seat: &SeatId, moment: &Moment, answer: &str) -> Result<()> {
        self.handle(id)?.answer(seat, moment, answer)
    }
    fn events_since(&self, id: &MatchId, cursor: u64) -> Result<Vec<Event>> {
        match self.handle(id) {
            Ok(h) => Ok(h.events_since(cursor)),
            // An upcoming room has one event so far: the actor's first event
            // is the same `MatchStarting`, so cursors carry over at start.
            Err(e) => match self.lobby().starts_at(id) {
                Some(at) if cursor == 0 => Ok(vec![Event::MatchStarting(id.clone(), at)]),
                Some(_) => Ok(Vec::new()),
                // Evicted or from before a restart: the public archive.
                None => {
                    let a = match self.archived(id) {
                        Ok(a) => a,
                        // On its way between processes: try again shortly.
                        Err(_) if matches!(e, Error::Limit(_)) => return Err(e),
                        Err(a) => return Err(a),
                    };
                    let from = (cursor.min(a.events.len() as u64)) as usize;
                    Ok(a.events[from..].to_vec())
                }
            },
        }
    }
    fn rooms(&self) -> Result<Vec<RoomInfo>> {
        Ok(self.lobby().rooms())
    }
    fn join(&self, player: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        self.lobby().join(player, req)
    }
    fn play_now(&self, player: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        self.start_now(player, req)
    }
    fn room_views(&self) -> Result<Vec<RoomView>> {
        let v = self.lobby().room_views();
        Ok(v.into_iter().map(|v| self.with_emblems(v)).collect())
    }
    fn live_matches(&self) -> Result<Vec<LiveMatch>> {
        let live: Vec<(MatchId, Handle)> = lock(&self.0.matches)
            .iter()
            .filter(|(_, h)| running(h))
            .map(|(id, h)| (id.clone(), h.clone()))
            .collect();
        let mut out = Vec::new();
        for (id, h) in live {
            let Some((country, base)) = lock(&self.0.shown)
                .get(&id)
                .map(|x| (x.country.clone(), x.seats.clone()))
            else {
                continue;
            };
            let (st, seats) = self.seats_now(&h, &base);
            out.push(LiveMatch {
                match_id: id,
                country,
                season: st.season.0,
                seats,
            });
        }
        Ok(out)
    }
    fn recent_matches(&self, limit: usize) -> Result<Vec<RecentMatch>> {
        let ids: Vec<MatchId> = lock(&self.0.ended)
            .iter()
            .rev()
            .take(limit.min(100))
            .cloned()
            .collect();
        let mut out = Vec::new();
        for id in ids {
            let Ok(h) = self.handle(&id) else { continue };
            let Some((country, base, ended_at)) = lock(&self.0.shown)
                .get(&id)
                .map(|x| (x.country.clone(), x.seats.clone(), x.ended_at.unwrap_or(0)))
            else {
                continue;
            };
            let (st, seats) = self.seats_now(&h, &base);
            out.push(RecentMatch {
                match_id: id,
                country,
                ended_at,
                winner_colour: st.winner.map(|w| w.0),
                path: st.path,
                season: st.season.0,
                seats,
            });
        }
        Ok(out)
    }
    fn create_private(&self, player: &PlayerId, req: &JoinRequest) -> Result<PrivateRoom> {
        let req = self.named(player, req)?;
        let mut pr = self.lobby().create_private(player, &req, os_seed)?;
        self.emblems(&mut pr.view.seats);
        Ok(pr)
    }
    fn join_code(&self, player: &PlayerId, code: &str, req: &JoinRequest) -> Result<Ticket> {
        let req = self.named(player, req)?;
        self.lobby().join_code(player, code, &req)
    }
    fn start_private(&self, player: &PlayerId) -> Result<()> {
        self.lobby().start_private(player)?;
        // Start it now rather than on the next tick.
        let now = self.lobby().now();
        self.tick(now);
        Ok(())
    }
    fn private_view(&self, code: &str) -> Result<RoomView> {
        let v = self.lobby().private_view(code)?;
        Ok(self.with_emblems(v))
    }
    fn owner_view(&self, id: &MatchId, token: &str) -> Result<String> {
        self.owner_view_of(id, token)
    }
    fn owner_directive(&self, id: &MatchId, token: &str, text: &str) -> Result<()> {
        self.owner_directive_of(id, token, text)
    }
    fn pledges(&self, id: &MatchId, seat: &SeatId) -> Result<Vec<(String, bool)>> {
        Ok(self.handle(id)?.pledges(seat).unwrap_or_default())
    }
    fn owner_token(&self, id: &MatchId, player: &PlayerId) -> Result<Option<String>> {
        Ok(self
            .seat_of(id, player)?
            .map(|s| self.0.signer.owner_token(id, &s)))
    }
    fn seat_of(&self, id: &MatchId, player: &PlayerId) -> Result<Option<SeatId>> {
        match self.handle(id) {
            Ok(h) => Ok(h.seat_of(player)),
            Err(e @ Error::Limit(_)) => Err(e),
            Err(_) => Ok(self.lobby().seat_of(id, player)),
        }
    }
    fn moment(&self, id: &MatchId, seat: &SeatId) -> Result<Option<MomentView>> {
        Ok(self.handle(id)?.moment(seat))
    }
    fn draft(&self, id: &MatchId, seat: &SeatId, moment: &Moment, draft: &Draft) -> Result<()> {
        self.handle(id)?.draft(seat, moment, draft)
    }
    fn command(&self, id: &MatchId, seat: &SeatId, command: &Command) -> Result<()> {
        self.handle(id)?.command(seat, command)
    }
    fn watching(&self, id: &MatchId, seat: &SeatId) -> Result<()> {
        self.handle(id)?.watching(seat);
        Ok(())
    }
    fn directive(&self, id: &MatchId, seat: &SeatId, text: &str) -> Result<()> {
        self.handle(id)?.directive(seat, text)
    }
    fn history(&self, id: &MatchId) -> Result<Vec<MatchState>> {
        Ok(self.archived(id)?.history.clone())
    }
    fn replay(&self, id: &MatchId) -> Result<String> {
        match self.handle(id) {
            Ok(h) => h.replay(),
            Err(e) => self.0.store.load(id)?.ok_or(e),
        }
    }
    fn world(&self, player: Option<&PlayerId>) -> Result<World> {
        let _ = player;
        // No influence store yet: every country is on the map, nobody holds one.
        let countries = self
            .0
            .maps
            .iter()
            .map(|(id, m)| CountryShares {
                id: id.clone(),
                name: m.name.clone(),
                population: m
                    .regions
                    .iter()
                    .map(|r| r.population.to_f64().max(0.0))
                    .sum::<f64>()
                    .round() as u64,
                matches: 0,
                shares: vec![],
            })
            .collect();
        Ok(World::from_shares(
            Era::at(now()),
            None,
            countries,
            &BTreeMap::new(),
        ))
    }
    fn replay_seasons(&self, id: &MatchId) -> Result<Vec<SeasonOwners>> {
        let cached = |id: &MatchId| {
            lock(&self.0.owners)
                .iter()
                .find(|(m, _)| m == id)
                .map(|(_, o)| o.to_vec())
        };
        if let Some(o) = cached(id) {
            return Ok(o);
        }
        let log = self.replay(id)?;
        let _one = lock(&self.0.replaying);
        if let Some(o) = cached(id) {
            return Ok(o);
        }
        let signed: SignedLog =
            serde_json::from_str(&log).map_err(|e| Error::Invalid(format!("stored log: {e}")))?;
        let record: Record = serde_json::from_str(&signed.body)
            .map_err(|e| Error::Invalid(format!("stored log: {e}")))?;
        let map = self
            .0
            .maps
            .get(&record.country)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("map {}", record.country)))?;
        let owners = Arc::new(season_owners(&record, map, self.0.tuning.clone())?);
        let mut c = lock(&self.0.owners);
        if c.len() >= OWNERS_CACHED {
            c.pop_front();
        }
        c.push_back((id.clone(), owners.clone()));
        Ok(owners.to_vec())
    }
}

impl SeatAllocator for MatchServer {
    fn seat_guest(&self, room: &str, guest: &PlayerId) -> Result<Option<SeatId>> {
        Ok(self.lobby().seat_guest(room, guest))
    }
    fn next_room(&self, inviter: &PlayerId) -> Result<Option<String>> {
        Ok(self.lobby().next_room(inviter))
    }
}
