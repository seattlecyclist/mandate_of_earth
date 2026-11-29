//! Rooms (spec §3 "Live match format"): each playable country has one open
//! room. The first player to join starts a short countdown (`join_wait_secs`,
//! one minute by default) so friends and other players can take seats; the room
//! starts when it runs out, or at once when every seat is taken, and house
//! personas fill every empty seat. A room nobody joins starts on the fixed
//! interval (the server runs those only when house-only rooms are allowed).
//! "Play now" makes a private room for one player that starts at once.
//! A private room is never listed: friends join it by its code, the host
//! starts it (or it starts when full), and it closes unstarted after
//! `private_wait_secs`.
//!
//! Pure and clock-free: the caller passes `now` (unix seconds) and a seed.
//! Every player text is cleaned and capped here before it is stored.

use std::collections::{BTreeMap, VecDeque};

use mandate_agents::clean;
use mandate_agents::persona::Persona;
use mandate_types::{
    Error, JoinRequest, MatchId, PlayerId, PrivateRoom, Result, RoomInfo, RoomKind, RoomState,
    RoomView, SeatFill, SeatId, SeatInfo, Ticket,
};

use crate::bridge::{bloc, seat};

/// Longest civilization name, in characters.
pub const MAX_CIV: usize = 40;
/// Longest charter brief, in characters.
pub const MAX_CHARTER: usize = 1_200;
/// Most pledges per charter.
pub const MAX_PLEDGES: usize = 3;
/// Longest pledge key, in characters.
pub const MAX_PLEDGE: usize = 40;
/// Most upcoming rooms one player may hold seats in, so nobody hoards seats.
pub const MAX_ROOMS_PER_PLAYER: usize = 2;
/// Characters in a private room code.
pub const CODE_LEN: usize = 10;
/// Room code alphabet: digits and capitals without look-alikes (0 O 1 I L),
/// 31 symbols, so a code holds about 50 bits.
pub const CODE_ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
/// Longest mandate line shown in a room seat, in characters.
pub const MAX_MANDATE_LINE: usize = 80;
/// Private room codes remembered after their room starts or closes, so the
/// invite page can say which.
pub const MAX_PAST_CODES: usize = 1_000;

/// Room settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomConfig {
    /// Playable country map ids, such as `us`.
    pub countries: Vec<String>,
    /// Seconds between a country's rooms when nobody joins (1800 at launch).
    pub interval_secs: u64,
    /// Seconds from a room's first join to its start (60 at launch).
    pub join_wait_secs: u64,
    /// Seats per match.
    pub seats: u8,
    /// Seconds a private room waits for its host to start it before closing.
    pub private_wait_secs: u64,
}

impl Default for RoomConfig {
    fn default() -> Self {
        RoomConfig {
            countries: vec!["us".into()],
            interval_secs: 1_800,
            join_wait_secs: 60,
            seats: 4,
            private_wait_secs: 1_800,
        }
    }
}

/// A player's cleaned charter.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Charter {
    /// Public civilization name.
    pub civ: String,
    /// Brief; untrusted, fenced before it reaches a model.
    pub charter: String,
    /// Pledge keys.
    pub pledges: Vec<String>,
    /// Risk 1 to 5.
    pub risk: u8,
}

/// Who sits in a seat once the room starts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Occupant {
    /// A player's agent; `None` charter means an invited guest who has not sent one yet.
    Player(PlayerId, Option<Charter>),
    /// A house persona.
    House(Persona),
}

/// A room that reached its start time.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Started {
    /// Match id.
    pub id: MatchId,
    /// Country map id.
    pub country: String,
    /// Start time.
    pub starts_at: u64,
    /// Match seed.
    pub seed: u64,
    /// Seats in bloc order.
    pub seats: Vec<Occupant>,
}

/// How a room fills and starts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// Listed; starts a minute after its first join, or when full.
    Public,
    /// Play now: one player, starts at once, never offered to others.
    Instant,
    /// Never listed; joined by `code`; started by `host` or when full; closes
    /// unstarted at `closes_at`.
    Private {
        /// The player who opened it.
        host: PlayerId,
        /// The invite code.
        code: String,
        /// When it closes if not started.
        closes_at: u64,
        /// The host pressed Start.
        started: bool,
    },
}

/// How long past its start a saved room may still start after a restart.
/// A deploy swaps owners in seconds; older rooms were never ticked.
pub const STALE_ROOM_SECS: u64 = 300;

/// One upcoming room. Public so the server can persist the lobby.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Room {
    /// Country map id.
    pub country: String,
    /// When it starts; for an unstarted private room, when it closes.
    pub starts_at: u64,
    /// Seats in bloc order.
    pub seats: Vec<Option<(PlayerId, Option<Charter>)>>,
    /// How it fills and starts.
    pub kind: Kind,
}

impl Room {
    fn private_code(&self) -> Option<&str> {
        match &self.kind {
            Kind::Private { code, .. } => Some(code),
            _ => None,
        }
    }
    fn host(&self) -> Option<&PlayerId> {
        match &self.kind {
            Kind::Private { host, .. } => Some(host),
            _ => None,
        }
    }
}

/// Every room not yet started.
#[derive(Debug)]
pub struct Lobby {
    cfg: RoomConfig,
    rooms: BTreeMap<MatchId, Room>,
    /// The time of the last tick.
    now: u64,
    /// Makes room ids unique within a second.
    seq: u64,
    /// Private rooms that started or closed, newest last, by code.
    past: VecDeque<(String, RoomView)>,
}

/// What a restart keeps of the lobby: every upcoming room with its seats,
/// charters, codes and times. The recently-closed code list is not kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedLobby {
    /// Upcoming rooms by id.
    pub rooms: BTreeMap<MatchId, Room>,
    /// The id sequence, so new ids never repeat a saved one.
    pub seq: u64,
}

/// Codes are case-insensitive and may be pasted with spaces.
fn norm_code(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace())
        .take(CODE_LEN + 1)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn charter_of(req: &JoinRequest) -> Charter {
    let mut pledges: Vec<String> = Vec::new();
    for p in req.pledges.iter().take(MAX_PLEDGES) {
        let p = clean(p, MAX_PLEDGE);
        if !p.is_empty() && !pledges.contains(&p) {
            pledges.push(p);
        }
    }
    Charter {
        civ: clean(&req.civ, MAX_CIV),
        charter: clean(&req.charter, MAX_CHARTER),
        pledges,
        risk: req.risk.clamp(1, 5),
    }
}

impl Lobby {
    /// An empty lobby; call [`Lobby::tick`] to open rooms.
    pub fn new(cfg: RoomConfig) -> Lobby {
        Lobby {
            cfg,
            rooms: BTreeMap::new(),
            now: 0,
            seq: 0,
            past: VecDeque::new(),
        }
    }

    /// The rooms a restart must keep.
    pub fn saved(&self) -> SavedLobby {
        SavedLobby {
            rooms: self.rooms.clone(),
            seq: self.seq,
        }
    }

    /// Take back the rooms another process saved. Rooms this process opened
    /// meanwhile stay unless a saved room has the same id. A saved room due
    /// more than [`STALE_ROOM_SECS`] before `now` is dropped: a live owner
    /// would have started it (or closed it) long ago, so its seats are stale.
    pub fn restore(&mut self, mut saved: SavedLobby, now: u64) {
        saved
            .rooms
            .retain(|_, r| r.starts_at.saturating_add(STALE_ROOM_SECS) >= now);
        // One open public room per country: an empty one opened here gives
        // way to the saved one, which may hold players.
        self.rooms.retain(|_, r| {
            r.kind != Kind::Public
                || r.seats.iter().any(Option::is_some)
                || !saved
                    .rooms
                    .values()
                    .any(|o| o.kind == Kind::Public && o.country == r.country)
        });
        self.rooms.extend(saved.rooms);
        self.seq = self.seq.max(saved.seq);
    }

    /// The time of the last tick; joins are timed from it.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Move the lobby clock forward to `now` (never back), so ids and times
    /// made before the first tick are real.
    pub fn advance(&mut self, now: u64) {
        self.now = self.now.max(now);
    }

    fn new_id(&mut self, country: &str) -> MatchId {
        self.seq += 1;
        MatchId::new(format!("{country}-{}-{}", self.now, self.seq))
    }

    fn slot_start(&self, now: u64) -> u64 {
        let i = self.cfg.interval_secs.max(60);
        (now / i + 1) * i
    }

    /// Open each country's next room if missing, and hand back every room
    /// whose start time has come or whose seats are all taken, with empty seats
    /// filled by house personas. `seed` gives each started room its seed (from
    /// the OS RNG in production).
    pub fn tick(&mut self, now: u64, mut seed: impl FnMut() -> u64) -> Vec<Started> {
        self.now = self.now.max(now);
        // Private rooms nobody started close, freeing their codes.
        let closing: Vec<MatchId> = self
            .rooms
            .iter()
            .filter(|(_, r)| match r.kind {
                Kind::Private {
                    started, closes_at, ..
                } => !started && now >= closes_at && r.seats.iter().any(Option::is_none),
                _ => false,
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in closing {
            let mut v = self.view(&id, &self.rooms[&id]);
            v.state = RoomState::Closed;
            v.starts_at = None;
            self.remember(&self.rooms[&id].clone(), v);
            self.rooms.remove(&id);
        }
        let due: Vec<MatchId> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.starts_at <= now || r.seats.iter().all(Option::is_some))
            .map(|(id, _)| id.clone())
            .collect();
        let mut out = Vec::new();
        for id in due {
            if self.rooms[&id].private_code().is_some() {
                let mut v = self.view(&id, &self.rooms[&id]);
                v.state = RoomState::Started;
                v.starts_at = Some(now);
                v.closes_at = None;
                v.match_id = Some(id.clone());
                self.remember(&self.rooms[&id].clone(), v);
            }
            let r = self.rooms.remove(&id).expect("listed");
            let seed = seed();
            let mut house = Persona::ALL.iter().cycle().skip((seed % 5) as usize);
            let seats = r
                .seats
                .into_iter()
                .map(|s| match s {
                    Some((p, c)) => Occupant::Player(p, c),
                    None => Occupant::House(*house.next().expect("cycle")),
                })
                .collect();
            out.push(Started {
                id,
                country: r.country,
                starts_at: r.starts_at.min(now),
                seed,
                seats,
            });
        }
        let start = self.slot_start(now);
        for c in self.cfg.countries.clone() {
            if self
                .rooms
                .values()
                .any(|r| r.country == c && r.kind == Kind::Public)
            {
                continue;
            }
            let id = self.new_id(&c);
            self.rooms.insert(
                id,
                Room {
                    country: c,
                    starts_at: start,
                    seats: vec![None; self.cfg.seats as usize],
                    kind: Kind::Public,
                },
            );
        }
        out
    }

    /// A private room for `player` that starts on the next tick, with house
    /// agents in every other seat.
    pub fn play_now(&mut self, player: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        if !self.cfg.countries.contains(&req.country) {
            return Err(Error::NotFound("country".into()));
        }
        let c = charter_of(req);
        if c.civ.is_empty() {
            return Err(Error::Invalid("civilization name is empty".into()));
        }
        if self.held_by(player).len() >= MAX_ROOMS_PER_PLAYER {
            return Err(Error::Limit("seats in too many upcoming rooms".into()));
        }
        let id = self.new_id(&req.country);
        let mut seats = vec![None; self.cfg.seats.max(1) as usize];
        let i = req
            .seat
            .as_ref()
            .and_then(|w| bloc(w, seats.len()))
            .unwrap_or(0);
        seats[i] = Some((player.clone(), Some(c)));
        self.rooms.insert(
            id.clone(),
            Room {
                country: req.country.clone(),
                starts_at: self.now,
                seats,
                kind: Kind::Instant,
            },
        );
        Ok(Ticket {
            match_id: id,
            seat: seat(i),
            starts_at: self.now,
        })
    }

    /// Public rooms open for joining, soonest first.
    pub fn rooms(&self) -> Vec<RoomInfo> {
        let soon = self.now + self.cfg.join_wait_secs;
        let mut v: Vec<RoomInfo> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.kind == Kind::Public)
            .map(|(id, r)| {
                let players = r.seats.iter().filter(|s| s.is_some()).count() as u8;
                RoomInfo {
                    match_id: id.clone(),
                    country: r.country.clone(),
                    starts_at: if players == 0 {
                        r.starts_at.min(soon)
                    } else {
                        r.starts_at
                    },
                    seats: self.cfg.seats,
                    players,
                }
            })
            .collect();
        v.sort_by_key(|r| r.starts_at);
        v
    }

    /// Public rooms with their seats, soonest first. Never private ones.
    pub fn room_views(&self) -> Vec<RoomView> {
        let mut v: Vec<RoomView> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.kind == Kind::Public)
            .map(|(id, r)| self.view(id, r))
            .collect();
        v.sort_by_key(|r| r.starts_at.unwrap_or(u64::MAX));
        v
    }

    fn remember(&mut self, r: &Room, v: RoomView) {
        if let Some(code) = r.private_code() {
            if self.past.len() >= MAX_PAST_CODES {
                self.past.pop_front();
            }
            self.past.push_back((code.to_owned(), v));
        }
    }

    /// The public view of a waiting room: who sits where, by agent name.
    /// Emblems are left for the server to fill in.
    fn view(&self, id: &MatchId, r: &Room) -> RoomView {
        let seats: Vec<SeatInfo> = r
            .seats
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let c = s.as_ref().and_then(|(_, c)| c.as_ref());
                SeatInfo {
                    colour: seat(i).0,
                    kind: if s.is_some() {
                        SeatFill::Player
                    } else {
                        SeatFill::Open
                    },
                    agent_name: c.map(|c| c.civ.clone()),
                    emblem: None,
                    mandate_line: c
                        .map(|c| clean(&c.charter, MAX_MANDATE_LINE))
                        .filter(|l| !l.is_empty()),
                    regions: None,
                }
            })
            .collect();
        let anyone = r.seats.iter().any(Option::is_some);
        match &r.kind {
            Kind::Private {
                host,
                closes_at,
                started,
                ..
            } => RoomView {
                room: id.clone(),
                country: r.country.clone(),
                kind: RoomKind::Private,
                state: if *started {
                    RoomState::Starting
                } else {
                    RoomState::Waiting
                },
                starts_at: started.then_some(r.starts_at),
                closes_at: Some(*closes_at),
                match_id: None,
                host_name: r
                    .seats
                    .iter()
                    .flatten()
                    .find(|(p, _)| p == host)
                    .and_then(|(_, c)| c.as_ref().map(|c| c.civ.clone())),
                seats,
            },
            _ => RoomView {
                room: id.clone(),
                country: r.country.clone(),
                kind: RoomKind::Public,
                state: if anyone {
                    RoomState::Starting
                } else {
                    RoomState::Waiting
                },
                starts_at: anyone.then_some(r.starts_at),
                closes_at: None,
                match_id: None,
                host_name: None,
                seats,
            },
        }
    }

    /// Open a private room hosted by `host`, seated as asked. `rand` draws
    /// the code (the OS RNG in production).
    pub fn create_private(
        &mut self,
        host: &PlayerId,
        req: &JoinRequest,
        mut rand: impl FnMut() -> u64,
    ) -> Result<PrivateRoom> {
        if !self.cfg.countries.contains(&req.country) {
            return Err(Error::NotFound("country".into()));
        }
        let c = charter_of(req);
        if c.civ.is_empty() {
            return Err(Error::Invalid("civilization name is empty".into()));
        }
        if self.rooms.values().any(|r| r.host() == Some(host)) {
            return Err(Error::Limit("one_open_room".into()));
        }
        if self.held_by(host).len() >= MAX_ROOMS_PER_PLAYER {
            return Err(Error::Limit("seats in too many upcoming rooms".into()));
        }
        let code = loop {
            let code: String = (0..CODE_LEN)
                .map(|_| CODE_ALPHABET[(rand() % CODE_ALPHABET.len() as u64) as usize] as char)
                .collect();
            if !self.rooms.values().any(|r| r.private_code() == Some(&code)) {
                break code;
            }
        };
        let id = self.new_id(&req.country);
        let n = self.cfg.seats.max(1) as usize;
        let i = req.seat.as_ref().and_then(|w| bloc(w, n)).unwrap_or(0);
        let mut seats = vec![None; n];
        seats[i] = Some((host.clone(), Some(c)));
        let closes_at = self.now + self.cfg.private_wait_secs;
        self.rooms.insert(
            id.clone(),
            Room {
                country: req.country.clone(),
                starts_at: closes_at,
                seats,
                kind: Kind::Private {
                    host: host.clone(),
                    code: code.clone(),
                    closes_at,
                    started: false,
                },
            },
        );
        let view = self.view(&id, &self.rooms[&id]);
        Ok(PrivateRoom {
            ticket: Ticket {
                match_id: id,
                seat: seat(i),
                starts_at: closes_at,
            },
            code,
            view,
        })
    }

    fn by_code(&self, code: &str) -> Result<(&MatchId, &Room)> {
        let code = norm_code(code);
        self.rooms
            .iter()
            .find(|(_, r)| {
                matches!(&r.kind, Kind::Private { code: c, started: false, closes_at, .. }
                    if *c == code && self.now < *closes_at)
            })
            .ok_or_else(|| {
                if self.past.iter().any(|(c, _)| *c == code) {
                    Error::NotFound("closed".into())
                } else {
                    Error::NotFound("unknown".into())
                }
            })
    }

    /// The private room with this code: open, or recently started or closed.
    pub fn private_view(&self, code: &str) -> Result<RoomView> {
        let norm = norm_code(code);
        if let Some((id, r)) = self
            .rooms
            .iter()
            .find(|(_, r)| r.private_code() == Some(norm.as_str()))
        {
            return Ok(self.view(id, r));
        }
        self.past
            .iter()
            .rev()
            .find(|(c, _)| *c == norm)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| Error::NotFound("unknown".into()))
    }

    /// Take a seat in the private room with this code, or update the
    /// charter of the seat already held there.
    pub fn join_code(
        &mut self,
        player: &PlayerId,
        code: &str,
        req: &JoinRequest,
    ) -> Result<Ticket> {
        let c = charter_of(req);
        if c.civ.is_empty() {
            return Err(Error::Invalid("civilization name is empty".into()));
        }
        let id = self.by_code(code)?.0.clone();
        let seat = self.take(&id, player, Some(c), req.seat.as_ref())?;
        let r = self.rooms.get_mut(&id).expect("taken");
        Ok(Ticket {
            match_id: id.clone(),
            seat,
            starts_at: r.starts_at,
        })
    }

    /// The host starts their private room on the next tick.
    pub fn start_private(&mut self, host: &PlayerId) -> Result<Ticket> {
        let now = self.now;
        let (id, r) = self
            .rooms
            .iter_mut()
            .find(|(_, r)| r.host() == Some(host))
            .ok_or_else(|| Error::Forbidden("only the host can start a private room".into()))?;
        if let Kind::Private { started, .. } = &mut r.kind {
            *started = true;
        }
        r.starts_at = now;
        let i = r
            .seats
            .iter()
            .position(|s| s.as_ref().is_some_and(|(p, _)| p == host))
            .unwrap_or(0);
        Ok(Ticket {
            match_id: id.clone(),
            seat: seat(i),
            starts_at: now,
        })
    }

    fn held_by(&self, player: &PlayerId) -> Vec<(&MatchId, usize)> {
        self.rooms
            .iter()
            .filter_map(|(id, r)| {
                r.seats
                    .iter()
                    .position(|s| s.as_ref().is_some_and(|(p, _)| p == player))
                    .map(|i| (id, i))
            })
            .collect()
    }

    fn take(
        &mut self,
        room: &MatchId,
        player: &PlayerId,
        c: Option<Charter>,
        want: Option<&SeatId>,
    ) -> Result<SeatId> {
        if let Some((_, i)) = self.held_by(player).into_iter().find(|(id, _)| *id == room) {
            // Already seated: a guest sending their charter, or a player replacing theirs.
            let r = self.rooms.get_mut(room).expect("held");
            if let (Some(slot), Some(c)) = (r.seats[i].as_mut(), c) {
                slot.1 = Some(c);
            }
            return Ok(seat(i));
        }
        if self.held_by(player).len() >= MAX_ROOMS_PER_PLAYER {
            return Err(Error::Limit("seats in too many upcoming rooms".into()));
        }
        let soon = self.now + self.cfg.join_wait_secs;
        let r = self
            .rooms
            .get_mut(room)
            .filter(|r| r.kind != Kind::Instant)
            .ok_or_else(|| Error::NotFound("room".into()))?;
        let i = want
            .and_then(|w| bloc(w, r.seats.len()))
            .filter(|&i| r.seats[i].is_none())
            .or_else(|| r.seats.iter().position(Option::is_none))
            .ok_or_else(|| Error::Limit("room is full".into()))?;
        r.seats[i] = Some((player.clone(), c));
        // The first seat taken starts the countdown; later ones never delay it.
        if r.kind == Kind::Public {
            r.starts_at = r.starts_at.min(soon);
        }
        Ok(seat(i))
    }

    /// Seat a player in the country's next room with a seat free, or update
    /// their charter if they already sit in it.
    pub fn join(&mut self, player: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        if !self.cfg.countries.contains(&req.country) {
            return Err(Error::NotFound("country".into()));
        }
        let c = charter_of(req);
        if c.civ.is_empty() {
            return Err(Error::Invalid("civilization name is empty".into()));
        }
        let mut ids: Vec<(u64, MatchId)> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.country == req.country && r.kind == Kind::Public)
            .map(|(id, r)| (r.starts_at, id.clone()))
            .collect();
        ids.sort();
        let mut last = Error::NotFound("room".into());
        for (_, id) in ids {
            match self.take(&id, player, Some(c.clone()), req.seat.as_ref()) {
                Ok(seat) => {
                    let starts_at = self.rooms[&id].starts_at;
                    return Ok(Ticket {
                        match_id: id,
                        seat,
                        starts_at,
                    });
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Seat an invited guest in `room` where a house agent would sit.
    /// `None` if the room is full, started or unknown.
    pub fn seat_guest(&mut self, room: &str, guest: &PlayerId) -> Option<SeatId> {
        self.take(&MatchId::new(room), guest, None, None).ok()
    }

    /// The soonest upcoming room the inviter sits in.
    pub fn next_room(&self, inviter: &PlayerId) -> Option<String> {
        self.held_by(inviter)
            .into_iter()
            .min_by_key(|(id, _)| self.rooms[*id].starts_at)
            .map(|(id, _)| id.0.clone())
    }

    /// When an upcoming room starts, if it exists.
    pub fn starts_at(&self, room: &MatchId) -> Option<u64> {
        self.rooms.get(room).map(|r| r.starts_at)
    }

    /// An upcoming room's start time and the charter in seat `b`, when a
    /// player holds that seat.
    pub fn held_seat(&self, room: &MatchId, b: usize) -> Option<(u64, Option<Charter>)> {
        let r = self.rooms.get(room)?;
        let (_, c) = r.seats.get(b)?.as_ref()?;
        Some((r.starts_at, c.clone()))
    }

    /// The seat a player holds in an upcoming room.
    pub fn seat_of(&self, room: &MatchId, player: &PlayerId) -> Option<SeatId> {
        self.held_by(player)
            .into_iter()
            .find(|(id, _)| *id == room)
            .map(|(_, i)| seat(i))
    }
}

/// The public seats of a room that just started: player agents by name and
/// house agents by persona. Emblems and regions are filled in by the server.
pub fn lineup(st: &Started) -> Vec<SeatInfo> {
    st.seats
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let (kind, name, line) = match o {
                Occupant::Player(_, c) => (
                    SeatFill::Player,
                    c.as_ref().map(|c| c.civ.clone()),
                    c.as_ref()
                        .map(|c| clean(&c.charter, MAX_MANDATE_LINE))
                        .filter(|l| !l.is_empty()),
                ),
                Occupant::House(p) => (SeatFill::House, Some(p.name().to_owned()), None),
            };
            SeatInfo {
                colour: seat(i).0,
                kind,
                agent_name: name,
                emblem: None,
                mandate_line: line,
                regions: None,
            }
        })
        .collect()
}
