//! Postgres world store: influence won per era and stored civilizations.
//!
//! Only civilization names, opaque player ids and numbers are stored; no
//! personal data. Every query is parameterised, and every column is capped.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use mandate_types::services::WorldStore;
use mandate_types::{
    tally, CivLook, CountryTally, Error, MatchInfluence, PlayerId, Result, HOUSE_CIVS,
};
use postgres::{Client, NoTls};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS world_influence (
    match_id TEXT NOT NULL CHECK (length(match_id) <= 128),
    civ      TEXT NOT NULL CHECK (length(civ) <= 64),
    era      TEXT NOT NULL CHECK (length(era) <= 16),
    country  TEXT NOT NULL CHECK (length(country) <= 32),
    permille INT  NOT NULL CHECK (permille BETWEEN 0 AND 1000),
    PRIMARY KEY (match_id, civ)
);
CREATE INDEX IF NOT EXISTS world_influence_era ON world_influence (era);
CREATE TABLE IF NOT EXISTS world_civs (
    name       TEXT PRIMARY KEY CHECK (length(name) <= 64),
    player     TEXT NOT NULL UNIQUE CHECK (length(player) <= 128),
    color      TEXT NOT NULL CHECK (color ~ '^#[0-9a-f]{6}$'),
    emblem     TEXT NOT NULL CHECK (length(emblem) <= 16),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
ALTER TABLE world_civs ADD COLUMN IF NOT EXISTS name_key TEXT CHECK (length(name_key) <= 64);
ALTER TABLE world_civs ADD COLUMN IF NOT EXISTS renamed_at BIGINT;";

/// Unique agent names by key. Built after old rows get their keys; if old
/// rows collide the index is skipped and `save_civ` still checks in its
/// transaction.
const KEY_INDEX: &str =
    "CREATE UNIQUE INDEX IF NOT EXISTS world_civs_name_key ON world_civs (name_key)";

/// Most civilization looks fetched at once.
const MAX_LOOKS: usize = 200;

/// The world store in the shared Postgres.
pub struct PgWorld {
    client: Mutex<Client>,
}

impl std::fmt::Debug for PgWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PgWorld")
    }
}

fn db(e: postgres::Error) -> Error {
    if e.code() == Some(&postgres::error::SqlState::UNIQUE_VIOLATION) {
        return Error::Invalid("that name is taken by another agent".into());
    }
    Error::Internal(format!(
        "world store: {}",
        e.code().map(|c| c.code()).unwrap_or("io")
    ))
}

fn too_long(s: &str, n: usize) -> Result<()> {
    if s.len() > n {
        return Err(Error::Limit("value too long".into()));
    }
    Ok(())
}

impl PgWorld {
    /// Connect and create the tables if needed. The URL comes from the
    /// server's environment, never from source.
    pub fn connect(url: &str) -> Result<PgWorld> {
        let mut client = Client::connect(url, NoTls).map_err(db)?;
        client.batch_execute(SCHEMA).map_err(db)?;
        let old = client
            .query("SELECT name FROM world_civs WHERE name_key IS NULL", &[])
            .map_err(db)?;
        for r in old {
            let name: String = r.get(0);
            let key = mandate_types::name::name_key(&name);
            client
                .execute(
                    "UPDATE world_civs SET name_key = $2 WHERE name = $1",
                    &[&name, &key],
                )
                .map_err(db)?;
        }
        if client.batch_execute(KEY_INDEX).is_err() {
            eprintln!("world store: agent name keys collide; unique index skipped");
        }
        Ok(PgWorld {
            client: Mutex::new(client),
        })
    }

    fn client(&self) -> MutexGuard<'_, Client> {
        self.client.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl WorldStore for PgWorld {
    fn record_match(&self, m: &MatchInfluence) -> Result<()> {
        too_long(&m.match_id.0, 128)?;
        too_long(&m.era, 16)?;
        too_long(&m.country, 32)?;
        let mut c = self.client();
        let mut tx = c.transaction().map_err(db)?;
        for s in m.influence.iter().take(16) {
            too_long(&s.civ, 64)?;
            let p = s.share_permille.min(1000) as i32;
            tx.execute(
                "INSERT INTO world_influence (match_id, civ, era, country, permille)
                 VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
                &[&m.match_id.0, &s.civ, &m.era, &m.country, &p],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)
    }

    fn tallies(&self, era: &str) -> Result<Vec<CountryTally>> {
        too_long(era, 16)?;
        let rows = self
            .client()
            .query(
                "SELECT country, match_id, civ, permille FROM world_influence WHERE era = $1",
                &[&era],
            )
            .map_err(db)?;
        let rows: Vec<(String, String, String, u32)> = rows
            .iter()
            .map(|r| {
                (
                    r.get(0),
                    r.get(1),
                    r.get(2),
                    r.get::<_, i32>(3).max(0) as u32,
                )
            })
            .collect();
        Ok(tally(rows.iter().map(|(c, m, v, p)| {
            (c.as_str(), m.as_str(), v.as_str(), *p)
        })))
    }

    fn save_civ(&self, player: &PlayerId, name: &str, look: &CivLook) -> Result<()> {
        use mandate_types::name::{check_name, name_key, rename_at};
        let name = check_name(name)?;
        let key = name_key(&name);
        too_long(&player.0, 128)?;
        if HOUSE_CIVS.iter().any(|h| name_key(h) == key) {
            return Err(Error::Invalid("that name is taken by another agent".into()));
        }
        let mut c = self.client();
        let mut tx = c.transaction().map_err(db)?;
        let holder = tx
            .query_opt(
                "SELECT player FROM world_civs WHERE name_key = $1 FOR UPDATE",
                &[&key],
            )
            .map_err(db)?;
        if holder.is_some_and(|r| r.get::<_, String>(0) != player.0) {
            return Err(Error::Invalid("that name is taken by another agent".into()));
        }
        let mine = tx
            .query_opt(
                "SELECT name_key, renamed_at, extract(epoch FROM now())::BIGINT
                 FROM world_civs WHERE player = $1 FOR UPDATE",
                &[&player.0],
            )
            .map_err(db)?;
        let (current, last, now) = match &mine {
            Some(r) => (
                r.get::<_, Option<String>>(0),
                r.get::<_, Option<i64>>(1).map(|t| t.max(0) as u64),
                r.get::<_, i64>(2).max(0) as u64,
            ),
            None => (None, None, 0),
        };
        let renamed = rename_at(current.as_deref(), last, &key, now)?.map(|t| t as i64);
        tx.execute(
            "INSERT INTO world_civs (name, player, color, emblem, name_key, renamed_at)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (player) DO UPDATE SET name = EXCLUDED.name,
               color = EXCLUDED.color, emblem = EXCLUDED.emblem,
               name_key = EXCLUDED.name_key, renamed_at = EXCLUDED.renamed_at,
               updated_at = now()",
            &[&name, &player.0, &look.color, &look.emblem, &key, &renamed],
        )
        .map_err(db)?;
        tx.commit().map_err(db)
    }

    fn civ_of(&self, player: &PlayerId) -> Result<Option<String>> {
        if player.0.len() > 128 {
            return Ok(None);
        }
        let row = self
            .client()
            .query_opt(
                "SELECT name FROM world_civs WHERE player = $1",
                &[&player.0],
            )
            .map_err(db)?;
        Ok(row.map(|r| r.get(0)))
    }

    fn owner_of(&self, name: &str) -> Result<Option<PlayerId>> {
        if name.len() > 64 {
            return Ok(None);
        }
        let row = self
            .client()
            .query_opt(
                "SELECT player FROM world_civs WHERE name_key = $1",
                &[&mandate_types::name::name_key(name)],
            )
            .map_err(db)?;
        Ok(row.map(|r| PlayerId::new(r.get::<_, String>(0))))
    }

    fn looks(&self, names: &[String]) -> Result<BTreeMap<String, CivLook>> {
        use mandate_types::name::name_key;
        let names: Vec<&String> = names
            .iter()
            .filter(|n| n.len() <= 64)
            .take(MAX_LOOKS)
            .collect();
        let keys: Vec<String> = names.iter().map(|n| name_key(n)).collect();
        let rows = self
            .client()
            .query(
                "SELECT name_key, color, emblem FROM world_civs WHERE name_key = ANY($1)",
                &[&keys],
            )
            .map_err(db)?;
        let by_key: BTreeMap<String, CivLook> = rows
            .iter()
            .map(|r| {
                let look = CivLook {
                    color: r.get(1),
                    emblem: r.get(2),
                };
                (r.get(0), look)
            })
            .collect();
        Ok(names
            .into_iter()
            .zip(keys)
            .filter_map(|(n, k)| by_key.get(&k).map(|l| (n.clone(), l.clone())))
            .collect())
    }
}
