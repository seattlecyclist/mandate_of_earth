//! Where ended matches' signed logs live once they leave memory, so replays
//! survive restarts and eviction. Logs are public game records (no personal
//! data), stored exactly as signed.
//!
//! Beside them sits one private table, `match_player_links`: each player
//! seat's per-match pseudonym and a stable keyed player key, so the evals pull
//! can follow one player across matches (rematch rate). It is never served,
//! and holds no player id.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use mandate_types::{Error, MatchId, Result};
use postgres::{Client, NoTls};

/// Largest log stored, in bytes (the verifier's own cap).
pub const MAX_LOG_BYTES: usize = crate::log::MAX_LOG_BYTES;

/// Durable storage for signed logs. Calls may block; the server makes them
/// off the async runtime where it can.
pub trait LogStore: Send + Sync {
    /// Save a match's signed log JSON. Saving the same match twice keeps the first.
    fn save(&self, id: &MatchId, signed: &str) -> Result<()>;
    /// The signed log JSON, if stored.
    fn load(&self, id: &MatchId) -> Result<Option<String>>;
    /// Record each player seat's (pseudonym, player key) for a saved match.
    /// Private, for the evals pull only. Stores without it keep nothing.
    fn link(&self, _id: &MatchId, _links: &[(String, String)]) -> Result<()> {
        Ok(())
    }
    /// Save an ended match's public archive (final state and spectator
    /// events, JSON), so watch links keep working after eviction and
    /// restarts. Saving twice keeps the first. Stores without it keep nothing.
    fn save_public(&self, _id: &MatchId, _archive: &str) -> Result<()> {
        Ok(())
    }
    /// The public archive JSON, if stored.
    fn load_public(&self, _id: &MatchId) -> Result<Option<String>> {
        Ok(None)
    }
}

/// In-memory store for tests and single-process runs.
#[derive(Debug, Default)]
pub struct MemoryStore(
    Mutex<BTreeMap<MatchId, String>>,
    Mutex<LinkMap>,
    Mutex<BTreeMap<MatchId, String>>,
);

type LinkMap = BTreeMap<MatchId, Vec<(String, String)>>;

impl MemoryStore {
    /// The private player links saved for a match.
    pub fn links(&self, id: &MatchId) -> Vec<(String, String)> {
        let m = self.1.lock().unwrap_or_else(|e| e.into_inner());
        m.get(id).cloned().unwrap_or_default()
    }
}

impl LogStore for MemoryStore {
    fn save(&self, id: &MatchId, signed: &str) -> Result<()> {
        if signed.len() > MAX_LOG_BYTES {
            return Err(Error::Limit("log too large".into()));
        }
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.entry(id.clone()).or_insert_with(|| signed.to_owned());
        Ok(())
    }
    fn load(&self, id: &MatchId) -> Result<Option<String>> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned())
    }
    fn link(&self, id: &MatchId, links: &[(String, String)]) -> Result<()> {
        check_links(links)?;
        let mut m = self.1.lock().unwrap_or_else(|e| e.into_inner());
        m.entry(id.clone()).or_insert_with(|| links.to_vec());
        Ok(())
    }
    fn save_public(&self, id: &MatchId, archive: &str) -> Result<()> {
        if archive.len() > MAX_LOG_BYTES {
            return Err(Error::Limit("archive too large".into()));
        }
        let mut m = self.2.lock().unwrap_or_else(|e| e.into_inner());
        m.entry(id.clone()).or_insert_with(|| archive.to_owned());
        Ok(())
    }
    fn load_public(&self, id: &MatchId) -> Result<Option<String>> {
        Ok(self
            .2
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned())
    }
}

fn check_links(links: &[(String, String)]) -> Result<()> {
    if links.len() > 16 || links.iter().any(|(p, k)| p.len() > 64 || k.len() > 64) {
        return Err(Error::Limit("link too large".into()));
    }
    Ok(())
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS match_logs (
    match_id TEXT PRIMARY KEY CHECK (length(match_id) <= 128),
    signed   TEXT NOT NULL,
    saved_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS match_player_links (
    match_id   TEXT NOT NULL CHECK (length(match_id) <= 128),
    pseudonym  TEXT NOT NULL CHECK (length(pseudonym) <= 64),
    player_key TEXT NOT NULL CHECK (length(player_key) <= 64),
    PRIMARY KEY (match_id, pseudonym)
);
CREATE TABLE IF NOT EXISTS match_public (
    match_id TEXT PRIMARY KEY CHECK (length(match_id) <= 128),
    archive  TEXT NOT NULL,
    saved_at TIMESTAMPTZ NOT NULL DEFAULT now()
)";

/// Postgres store: one row per match, parameterised queries only.
pub struct PgStore {
    pub(crate) client: Arc<Mutex<Client>>,
}

impl std::fmt::Debug for PgStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PgStore")
    }
}

fn db(e: postgres::Error) -> Error {
    Error::Internal(format!(
        "log store: {}",
        e.code().map(|c| c.code()).unwrap_or("io")
    ))
}

impl PgStore {
    /// Connect and create the table if needed. The URL comes from the server's
    /// environment, never from source.
    pub fn connect(url: &str) -> Result<PgStore> {
        let mut client = Client::connect(url, NoTls).map_err(db)?;
        client.batch_execute(SCHEMA).map_err(db)?;
        Ok(PgStore {
            client: Arc::new(Mutex::new(client)),
        })
    }

    fn client(&self) -> std::sync::MutexGuard<'_, Client> {
        self.client.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl LogStore for PgStore {
    fn save(&self, id: &MatchId, signed: &str) -> Result<()> {
        if signed.len() > MAX_LOG_BYTES || id.0.len() > 128 {
            return Err(Error::Limit("log too large".into()));
        }
        self.client()
            .execute(
                "INSERT INTO match_logs (match_id, signed) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                &[&id.0, &signed],
            )
            .map_err(db)?;
        Ok(())
    }
    fn load(&self, id: &MatchId) -> Result<Option<String>> {
        if id.0.len() > 128 {
            return Ok(None);
        }
        let row = self
            .client()
            .query_opt(
                "SELECT signed FROM match_logs WHERE match_id = $1",
                &[&id.0],
            )
            .map_err(db)?;
        Ok(row.map(|r| r.get(0)))
    }
    fn link(&self, id: &MatchId, links: &[(String, String)]) -> Result<()> {
        if id.0.len() > 128 {
            return Err(Error::Limit("link too large".into()));
        }
        check_links(links)?;
        let mut c = self.client();
        for (p, k) in links {
            c.execute(
                "INSERT INTO match_player_links (match_id, pseudonym, player_key) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
                &[&id.0, p, k],
            )
            .map_err(db)?;
        }
        Ok(())
    }
    fn save_public(&self, id: &MatchId, archive: &str) -> Result<()> {
        if archive.len() > MAX_LOG_BYTES || id.0.len() > 128 {
            return Err(Error::Limit("archive too large".into()));
        }
        self.client()
            .execute(
                "INSERT INTO match_public (match_id, archive) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                &[&id.0, &archive],
            )
            .map_err(db)?;
        Ok(())
    }
    fn load_public(&self, id: &MatchId) -> Result<Option<String>> {
        if id.0.len() > 128 {
            return Ok(None);
        }
        let row = self
            .client()
            .query_opt(
                "SELECT archive FROM match_public WHERE match_id = $1",
                &[&id.0],
            )
            .map_err(db)?;
        Ok(row.map(|r| r.get(0)))
    }
}
