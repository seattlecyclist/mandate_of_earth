//! Signed, replayable match logs (spec §9 "Verification", §15 "Cheating").
//!
//! A [`Record`] holds the engine's [`MatchLog`] (seed, every validated input,
//! the state hash after each season) plus who sat where and how each moment
//! was decided. It is serialized once and that exact text is signed with
//! Ed25519, so verification never depends on re-serializing. [`verify_replay`]
//! checks the signature, then replays the engine and checks every season hash.
//! No model is re-run and nothing is judged by a model.
//!
//! The signing key comes from the key service at run time ([`Signer::from_hex`]);
//! it is never in source, printed or serialized.

use std::sync::Arc;

use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use mandate_agents::moment::ValidPropose;
use mandate_engine::{replay, replay_each, Map, MatchLog, Outcome, Standing, State, Tuning};
use mandate_types::{Error, MatchId, Result, SeasonOwners, SeatId, SeatKind, Share};
use serde::{Deserialize, Serialize};

/// Largest signed log accepted for verification, in bytes.
pub const MAX_LOG_BYTES: usize = 4 << 20;

/// Who sat in a seat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatRecord {
    /// Seat.
    pub seat: SeatId,
    /// Player agent, house agent or autopilot.
    pub kind: SeatKind,
    /// House persona key, for house seats.
    pub persona: Option<String>,
    /// Player seats: a pseudonym keyed by the log key and salted with the
    /// match id ([`Signer::pseudonym`]), so it can't be joined to the player
    /// or followed across matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    /// Public civilization name the seat played as (cleaned; untrusted text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub civ: Option<String>,
}

/// How one seat's moment was decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MomentRecord {
    /// Seasons completed when it opened.
    pub season: u32,
    /// Seat.
    pub seat: SeatId,
    /// `player`, `model`, `scripted`, `failed` or `deadline`.
    pub source: String,
    /// The public statement, cleaned. Untrusted text.
    pub statement: String,
    /// Micro-dollars of house fund spent.
    pub cost_micros: u64,
    /// `propose` or `respond`.
    #[serde(default = "propose")]
    pub round: String,
    /// The agent's private reason, already cleaned and capped by the
    /// validator. Untrusted text: fence it before rendering.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Red Phone: the draft the player saw and the call they made, for
    /// player seats whose agent offered options. Untrusted text throughout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<CallRecord>,
}

/// One Red Phone draft option, as validated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionRecord {
    /// Card label.
    pub label: String,
    /// Card pitch.
    pub pitch: String,
    /// What the option would have played.
    pub plan: ValidPropose,
}

/// The player's Red Phone call on one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallRecord {
    /// `pick`, `order` or `none` (the agent's plan stood).
    pub kind: String,
    /// The option played on a pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<u8>,
    /// The order, cleaned.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub order: String,
    /// Seconds into the window when the call was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_secs: Option<u32>,
    /// The agent's brief.
    #[serde(default)]
    pub brief: String,
    /// The agent's confidence in option 0.
    #[serde(default)]
    pub confidence: u8,
    /// Every option; `options[0]` is the agent's plan. With `pick`, the rest
    /// are the options not taken, for the What-If debrief.
    pub options: Vec<OptionRecord>,
}

fn propose() -> String {
    "propose".into()
}

/// Build that recorded a log: `MOE_BUILD` at compile time (deploys set the git sha).
pub const BUILD: &str = match option_env!("MOE_BUILD") {
    Some(b) => b,
    None => "dev",
};

/// Everything a match log holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Match.
    pub match_id: MatchId,
    /// Country map id.
    pub country: String,
    /// Start time, unix seconds.
    pub started_at: u64,
    /// Seats in bloc order.
    pub seats: Vec<SeatRecord>,
    /// Moments in the order they closed.
    pub moments: Vec<MomentRecord>,
    /// The engine's replay log.
    pub engine: MatchLog,
    /// [`BUILD`] of the server that played it.
    #[serde(default)]
    pub build: String,
    /// The rules constants it was played under (the engine log has their hash).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<Tuning>,
    /// The early victory, if any, as the server saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// Final placings and score breakdown, so a later engine can be diffed
    /// against what really happened without the old build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standings: Vec<Standing>,
}

/// A record and its signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedLog {
    /// First 8 bytes of the verifying key, hex; picks the key after rotation.
    pub key_id: String,
    /// The [`Record`] as JSON: exactly the bytes signed.
    pub body: String,
    /// Ed25519 signature over `body`, hex.
    pub sig: String,
}

/// The server's log signing key.
pub struct Signer {
    key: SigningKey,
}

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Signer({})", key_id(&self.verifying_key()))
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.trim();
    if s.len() != 2 * N || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The id of a verifying key.
pub fn key_id(k: &VerifyingKey) -> String {
    hex(&k.as_bytes()[..8])
}

/// Parse a verifying key published as 64 hex digits.
pub fn verifying_key(hex_key: &str) -> Result<VerifyingKey> {
    unhex::<32>(hex_key)
        .and_then(|b| VerifyingKey::from_bytes(&b).ok())
        .ok_or_else(|| Error::Invalid("bad verifying key".into()))
}

impl Signer {
    /// A signer from a 32-byte secret seed.
    pub fn from_seed(seed: [u8; 32]) -> Signer {
        Signer {
            key: SigningKey::from_bytes(&seed),
        }
    }

    /// A signer from 64 hex digits, as the key service hands it over.
    pub fn from_hex(secret: &str) -> Result<Signer> {
        unhex::<32>(secret)
            .map(Signer::from_seed)
            .ok_or_else(|| Error::Invalid("log key must be 64 hex digits".into()))
    }

    /// The public half, for verifiers.
    pub fn verifying_key(&self) -> VerifyingKey {
        self.key.verifying_key()
    }

    /// A player's pseudonym in one match: the first 8 bytes of a deterministic
    /// Ed25519 signature over the match and player ids. Without the key it is
    /// unpredictable, so served replays can't be joined to player ids.
    pub fn pseudonym(&self, m: &MatchId, player: &str) -> String {
        let msg = format!("moe-pseudonym\0{}\0{player}", m.0);
        format!("p{}", hex(&self.key.sign(msg.as_bytes()).to_bytes()[..8]))
    }

    /// A stable key for one player across matches, for the private
    /// cross-match link only. Keyed by the signing key, so it cannot be
    /// computed from a player id without that key, and it shares nothing with
    /// any match's pseudonym. Never put it in a record.
    pub fn player_key(&self, player: &str) -> String {
        let msg = format!("moe-player\0{player}");
        format!("k{}", hex(&self.key.sign(msg.as_bytes()).to_bytes()[..8]))
    }

    /// A player seat's owner token for one match (see [`crate::owner`]): "o"
    /// and 48 hex digits of a signature under its own domain. Deterministic,
    /// so it needs no storage, and unforgeable without the key.
    pub fn owner_token(&self, m: &MatchId, seat: &mandate_types::SeatId) -> String {
        let msg = format!("moe-owner\0{}\0{}", m.0, seat.0);
        format!("o{}", hex(&self.key.sign(msg.as_bytes()).to_bytes()[..24]))
    }

    /// Sign a running match's snapshot under its own domain, so a snapshot
    /// signature never passes as a match log's.
    pub fn sign_live(&self, body: String) -> SignedLog {
        let sig = self.key.sign(format!("moe-live\0{body}").as_bytes());
        SignedLog {
            key_id: key_id(&self.verifying_key()),
            body,
            sig: hex(&sig.to_bytes()),
        }
    }

    /// Check a snapshot signed by [`Signer::sign_live`] and return its body.
    pub fn verify_live<'a>(&self, s: &'a SignedLog) -> Result<&'a str> {
        let key = self.verifying_key();
        if s.key_id != key_id(&key) {
            return Err(Error::Invalid("snapshot signed with another key".into()));
        }
        let sig = unhex::<64>(&s.sig)
            .map(|b| Signature::from_bytes(&b))
            .ok_or_else(|| Error::Invalid("bad signature".into()))?;
        key.verify_strict(format!("moe-live\0{}", s.body).as_bytes(), &sig)
            .map_err(|_| Error::Invalid("snapshot signature does not match".into()))?;
        Ok(&s.body)
    }

    /// Serialize and sign a record.
    pub fn sign(&self, r: &Record) -> SignedLog {
        let body = serde_json::to_string(r).expect("record serialises");
        let sig = self.key.sign(body.as_bytes());
        SignedLog {
            key_id: key_id(&self.verifying_key()),
            body,
            sig: hex(&sig.to_bytes()),
        }
    }
}

/// Check the signature and size, then parse the record. Untrusted input.
pub fn verify(log: &SignedLog, key: &VerifyingKey) -> Result<Record> {
    if log.body.len() > MAX_LOG_BYTES {
        return Err(Error::Limit("log too large".into()));
    }
    if log.key_id != key_id(key) {
        return Err(Error::Invalid("log signed with another key".into()));
    }
    let sig = unhex::<64>(&log.sig)
        .map(|b| Signature::from_bytes(&b))
        .ok_or_else(|| Error::Invalid("bad signature".into()))?;
    key.verify_strict(log.body.as_bytes(), &sig)
        .map_err(|_| Error::Invalid("signature does not match".into()))?;
    serde_json::from_str(&log.body).map_err(|e| Error::Invalid(format!("log body: {e}")))
}

/// Verify the signature, then replay the engine and check every season hash.
pub fn verify_replay(
    log: &SignedLog,
    key: &VerifyingKey,
    map: Arc<Map>,
    tuning: Arc<Tuning>,
) -> Result<(Record, State)> {
    let r = verify(log, key)?;
    if r.engine.map_id != map.id || r.seats.len() != r.engine.blocs as usize {
        return Err(Error::Invalid(
            "log does not match this map or seats".into(),
        ));
    }
    let state = replay(map, tuning, &r.engine)?;
    Ok((r, state))
}

/// Region owners after every season, replayed natively from the record's
/// engine log (every season hash is checked). Uses the record's own tuning
/// when it carries one, else `tuning`.
pub fn season_owners(r: &Record, map: Arc<Map>, tuning: Arc<Tuning>) -> Result<Vec<SeasonOwners>> {
    if r.engine.map_id != map.id || r.seats.len() != r.engine.blocs as usize {
        return Err(Error::Invalid(
            "log does not match this map or seats".into(),
        ));
    }
    let tuning = r.tuning.clone().map(Arc::new).unwrap_or(tuning);
    // One entry per season the rules allow, no more.
    if r.engine.hashes.len() > tuning.seasons as usize {
        return Err(Error::Invalid("log has more seasons than its rules".into()));
    }
    let mut out = Vec::with_capacity(r.engine.hashes.len());
    let ids: Vec<_> = map.regions.iter().map(|g| g.id.clone()).collect();
    replay_each(map, tuning, &r.engine, |season, st| {
        let owners = ids
            .iter()
            .zip(&st.regions)
            .filter_map(|(id, g)| Some((id.clone(), r.seats.get(g.owner as usize)?.seat.clone())))
            .collect();
        out.push(SeasonOwners { season, owners });
    })?;
    Ok(out)
}

/// Influence each seated civilization won: its share of the country's
/// population in the regions it held at the end, in thousandths. Seats
/// without a civilization name are left out.
pub fn influence(r: &Record, end: &State) -> Vec<Share> {
    let mut held = vec![0f64; r.seats.len()];
    for g in &end.regions {
        if let Some(h) = held.get_mut(g.owner as usize) {
            *h += g.population.to_f64().max(0.0);
        }
    }
    let total: f64 = held.iter().sum();
    let mut out: Vec<Share> = Vec::new();
    for (seat, h) in r.seats.iter().zip(held) {
        let Some(civ) = seat.civ.clone() else {
            continue;
        };
        let p = if total > 0.0 {
            (h / total * 1000.0).round() as u32
        } else {
            0
        };
        match out.iter_mut().find(|s| s.civ == civ) {
            Some(s) => s.share_permille += p,
            None => out.push(Share {
                civ,
                share_permille: p,
            }),
        }
    }
    out
}
