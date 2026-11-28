//! Where ended matches' signed logs live once they leave memory, so replays
//! survive restarts and eviction. Logs are public game records (no personal
//! data), stored exactly as signed.

use std::collections::BTreeMap;
use std::sync::Mutex;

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
}

/// In-memory store for tests and single-process runs.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<BTreeMap<MatchId, String>>);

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
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS match_logs (
    match_id TEXT PRIMARY KEY CHECK (length(match_id) <= 128),
    signed   TEXT NOT NULL,
    saved_at TIMESTAMPTZ NOT NULL DEFAULT now()
)";

/// Postgres store: one row per match, parameterised queries only.
pub struct PgStore {
    client: Mutex<Client>,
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
            client: Mutex::new(client),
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
}
