//! Rooms (spec §3 "Live match format"): each playable country opens a room on a
//! fixed interval; players queue a charter for its next room; at start time the
//! room becomes a match and house personas fill every empty seat. A match starts
//! on time even with no players, so nobody waits.
//!
//! Pure and clock-free: the caller passes `now` (unix seconds) and a seed.
//! Every player text is cleaned and capped here before it is stored.

use std::collections::BTreeMap;

use mandate_agents::clean;
use mandate_agents::persona::Persona;
use mandate_types::{Error, JoinRequest, MatchId, PlayerId, Result, RoomInfo, SeatId, Ticket};

use crate::bridge::seat;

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

/// Room settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomConfig {
    /// Playable country map ids, such as `us`.
    pub countries: Vec<String>,
    /// Seconds between a country's rooms (1800 at launch).
    pub interval_secs: u64,
    /// Seats per match.
    pub seats: u8,
}

impl Default for RoomConfig {
    fn default() -> Self {
        RoomConfig {
            countries: vec!["us".into()],
            interval_secs: 1_800,
            seats: 4,
        }
    }
}

/// A player's cleaned charter.
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Occupant {
    /// A player's agent; `None` charter means an invited guest who has not sent one yet.
    Player(PlayerId, Option<Charter>),
    /// A house persona.
    House(Persona),
}

/// A room that reached its start time.
#[derive(Debug, Clone, PartialEq, Eq)]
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

#[derive(Debug, Clone)]
struct Room {
    country: String,
    starts_at: u64,
    seats: Vec<Option<(PlayerId, Option<Charter>)>>,
}

/// Every room not yet started.
#[derive(Debug)]
pub struct Lobby {
    cfg: RoomConfig,
    rooms: BTreeMap<MatchId, Room>,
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
        }
    }

    fn slot_start(&self, now: u64) -> u64 {
        let i = self.cfg.interval_secs.max(60);
        (now / i + 1) * i
    }

    /// Open each country's next room if missing, and hand back every room
    /// whose start time has come, with empty seats filled by house personas.
    /// `seed` gives each started room its seed (from the OS RNG in production).
    pub fn tick(&mut self, now: u64, mut seed: impl FnMut() -> u64) -> Vec<Started> {
        let due: Vec<MatchId> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.starts_at <= now)
            .map(|(id, _)| id.clone())
            .collect();
        let mut out = Vec::new();
        for id in due {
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
                starts_at: r.starts_at,
                seed,
                seats,
            });
        }
        let start = self.slot_start(now);
        for c in self.cfg.countries.clone() {
            let id = MatchId::new(format!("{c}-{start}"));
            self.rooms.entry(id).or_insert_with(|| Room {
                country: c,
                starts_at: start,
                seats: vec![None; self.cfg.seats as usize],
            });
        }
        out
    }

    /// Rooms open for joining, soonest first.
    pub fn rooms(&self) -> Vec<RoomInfo> {
        let mut v: Vec<RoomInfo> = self
            .rooms
            .iter()
            .map(|(id, r)| RoomInfo {
                match_id: id.clone(),
                country: r.country.clone(),
                starts_at: r.starts_at,
                seats: self.cfg.seats,
                players: r.seats.iter().filter(|s| s.is_some()).count() as u8,
            })
            .collect();
        v.sort_by_key(|r| r.starts_at);
        v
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

    fn take(&mut self, room: &MatchId, player: &PlayerId, c: Option<Charter>) -> Result<SeatId> {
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
        let r = self
            .rooms
            .get_mut(room)
            .ok_or_else(|| Error::NotFound("room".into()))?;
        let i = r
            .seats
            .iter()
            .position(Option::is_none)
            .ok_or_else(|| Error::Limit("room is full".into()))?;
        r.seats[i] = Some((player.clone(), c));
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
            .filter(|(_, r)| r.country == req.country)
            .map(|(id, r)| (r.starts_at, id.clone()))
            .collect();
        ids.sort();
        let mut last = Error::NotFound("room".into());
        for (starts_at, id) in ids {
            match self.take(&id, player, Some(c.clone())) {
                Ok(seat) => {
                    return Ok(Ticket {
                        match_id: id,
                        seat,
                        starts_at,
                    })
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Seat an invited guest in `room` where a house agent would sit.
    /// `None` if the room is full, started or unknown.
    pub fn seat_guest(&mut self, room: &str, guest: &PlayerId) -> Option<SeatId> {
        self.take(&MatchId::new(room), guest, None).ok()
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

    /// The seat a player holds in an upcoming room.
    pub fn seat_of(&self, room: &MatchId, player: &PlayerId) -> Option<SeatId> {
        self.held_by(player)
            .into_iter()
            .find(|(id, _)| *id == room)
            .map(|(_, i)| seat(i))
    }
}
