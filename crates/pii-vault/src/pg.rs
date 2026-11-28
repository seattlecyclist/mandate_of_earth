//! [`RecordStore`] on Postgres: the separate `moe_pii` database that only
//! pii-vault can connect to (see `deploy/host/postgres-setup.sh`).

use std::sync::Mutex;

use mandate_types::PlayerId;
use postgres::error::SqlState;
use postgres::{Client, NoTls, Row};

use crate::{BlindIndex, Field, Record, RecordStore, VaultError, WrappedKey};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS pii_records (
    player      text        NOT NULL,
    field       text        NOT NULL,
    blind_index bytea       CHECK (blind_index IS NULL OR length(blind_index) = 32),
    wrapped_key text        NOT NULL,
    sealed      bytea       NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (player, field)
);
CREATE UNIQUE INDEX IF NOT EXISTS pii_records_blind_index
    ON pii_records (field, blind_index) WHERE blind_index IS NOT NULL;
";

/// Postgres-backed store. One connection behind a mutex for now.
pub struct PgStore {
    client: Mutex<Client>,
}

fn db_err(e: postgres::Error) -> VaultError {
    // SQLSTATE only: never the query parameters.
    VaultError::Store(
        e.code()
            .map_or("connection".into(), |c| c.code().to_string()),
    )
}

impl PgStore {
    /// Connect and create the schema if needed. The connection goes over the
    /// host-only `moe-db` bridge, so TLS is not used on this hop.
    pub fn connect(url: &str) -> Result<Self, VaultError> {
        let mut client = Client::connect(url, NoTls).map_err(db_err)?;
        client.batch_execute(SCHEMA).map_err(db_err)?;
        Ok(Self {
            client: Mutex::new(client),
        })
    }

    /// Connect using the URL in the file named by `DATABASE_URL_FILE`.
    pub fn from_env() -> Result<Self, VaultError> {
        let path = std::env::var("DATABASE_URL_FILE")
            .map_err(|_| VaultError::Store("DATABASE_URL_FILE unset".into()))?;
        let url = zeroize::Zeroizing::new(
            std::fs::read_to_string(path).map_err(|_| VaultError::Store("url file".into()))?,
        );
        Self::connect(url.trim())
    }

    fn with<T>(
        &self,
        f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
    ) -> Result<T, VaultError> {
        let mut c = self
            .client
            .lock()
            .map_err(|_| VaultError::Store("poisoned".into()))?;
        f(&mut c).map_err(|e| {
            if e.code() == Some(&SqlState::UNIQUE_VIOLATION) {
                VaultError::Conflict
            } else {
                db_err(e)
            }
        })
    }
}

fn to_record(row: &Row) -> Result<Record, VaultError> {
    let field: String = row.get("field");
    let index: Option<Vec<u8>> = row.get("blind_index");
    Ok(Record {
        player: PlayerId::new(row.get::<_, String>("player")),
        field: Field::parse(&field).ok_or(VaultError::Store("unknown field".into()))?,
        index: index
            .map(|b| b.try_into().map(BlindIndex))
            .transpose()
            .map_err(|_| VaultError::Store("bad index".into()))?,
        wrapped_key: WrappedKey(row.get("wrapped_key")),
        sealed: row.get("sealed"),
    })
}

impl RecordStore for PgStore {
    fn put(&self, r: Record) -> Result<(), VaultError> {
        let index = r.index.map(|i| i.0.to_vec());
        self.with(|c| {
            c.execute(
                "INSERT INTO pii_records (player, field, blind_index, wrapped_key, sealed)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (player, field) DO UPDATE SET
                   blind_index = EXCLUDED.blind_index, wrapped_key = EXCLUDED.wrapped_key,
                   sealed = EXCLUDED.sealed, updated_at = now()",
                &[
                    &r.player.0,
                    &r.field.name(),
                    &index,
                    &r.wrapped_key.0,
                    &r.sealed,
                ],
            )
        })
        .map(|_| ())
    }

    fn get(&self, player: &PlayerId, field: &Field) -> Result<Option<Record>, VaultError> {
        let row = self.with(|c| {
            c.query_opt(
                "SELECT * FROM pii_records WHERE player = $1 AND field = $2",
                &[&player.0, &field.name()],
            )
        })?;
        row.as_ref().map(to_record).transpose()
    }

    fn find(&self, field: &Field, index: &BlindIndex) -> Result<Option<PlayerId>, VaultError> {
        let row = self.with(|c| {
            c.query_opt(
                "SELECT player FROM pii_records WHERE field = $1 AND blind_index = $2",
                &[&field.name(), &index.0.as_slice()],
            )
        })?;
        Ok(row.map(|r| PlayerId::new(r.get::<_, String>(0))))
    }

    fn delete_player(&self, player: &PlayerId) -> Result<usize, VaultError> {
        let n =
            self.with(|c| c.execute("DELETE FROM pii_records WHERE player = $1", &[&player.0]))?;
        Ok(n as usize)
    }

    fn list_wrapped(
        &self,
        after: Option<&(PlayerId, String)>,
        limit: usize,
    ) -> Result<Vec<(PlayerId, Field, WrappedKey)>, VaultError> {
        let (p, f) = after.map_or((String::new(), String::new()), |(p, f)| {
            (p.0.clone(), f.clone())
        });
        let first = after.is_none();
        let rows = self.with(|c| {
            c.query(
                "SELECT player, field, wrapped_key FROM pii_records
                 WHERE $1 OR (player COLLATE \"C\", field COLLATE \"C\") > ($2, $3)
                 ORDER BY player COLLATE \"C\", field COLLATE \"C\" LIMIT $4",
                &[&first, &p, &f, &(limit as i64)],
            )
        })?;
        rows.iter()
            .map(|r| {
                let field: String = r.get(1);
                Ok((
                    PlayerId::new(r.get::<_, String>(0)),
                    Field::parse(&field).ok_or(VaultError::Store("unknown field".into()))?,
                    WrappedKey(r.get(2)),
                ))
            })
            .collect()
    }

    fn swap_wrapped(
        &self,
        player: &PlayerId,
        field: &Field,
        old: &WrappedKey,
        new: WrappedKey,
    ) -> Result<bool, VaultError> {
        let n = self.with(|c| {
            c.execute(
                "UPDATE pii_records SET wrapped_key = $4, updated_at = now()
                 WHERE player = $1 AND field = $2 AND wrapped_key = $3",
                &[&player.0, &field.name(), &old.0, &new.0],
            )
        })?;
        Ok(n == 1)
    }
}

#[cfg(test)]
mod tests {
    //! Run with `MOE_PII_TEST_DATABASE_URL=postgres://...` pointing at a
    //! throwaway database. Skipped (passing) when unset.
    use super::*;
    use crate::{LocalKeyService, Vault};

    /// Tests share one database, so they take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn store() -> Option<PgStore> {
        let url = std::env::var("MOE_PII_TEST_DATABASE_URL").ok()?;
        let s = PgStore::connect(&url).unwrap();
        s.with(|c| c.batch_execute("TRUNCATE pii_records")).unwrap();
        Some(s)
    }

    fn store_no_truncate() -> PgStore {
        PgStore::connect(&std::env::var("MOE_PII_TEST_DATABASE_URL").unwrap()).unwrap()
    }

    #[test]
    fn vault_over_postgres() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = store() else { return };
        let v = Vault::new(LocalKeyService::ephemeral().unwrap(), s);
        let (a, b) = (PlayerId::new("pg-alice"), PlayerId::new("pg-bob"));
        v.set_email(&a, "a@x.com").unwrap();
        v.set_social_token(&a, "bluesky", b"tok").unwrap();
        assert_eq!(v.email_of(&a).unwrap().unwrap().as_str(), "a@x.com");
        assert_eq!(v.owner_of_email("A@x.com").unwrap(), Some(a.clone()));
        assert_eq!(
            v.set_email(&b, "a@x.com").unwrap_err(),
            VaultError::Conflict
        );
        v.set_email(&a, "a2@x.com").unwrap();
        assert_eq!(v.owner_of_email("a@x.com").unwrap(), None);
        assert_eq!(&v.social_token(&a, "bluesky").unwrap().unwrap()[..], b"tok");
        assert_eq!(v.rewrap_all(1).unwrap(), 2);
        assert_eq!(v.email_of(&a).unwrap().unwrap().as_str(), "a2@x.com");
        assert_eq!(v.forget_player(&a).unwrap(), 2);
        assert_eq!(v.email_of(&a).unwrap(), None);
    }

    #[test]
    fn database_holds_no_plaintext() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = store() else { return };
        let v = Vault::new(
            LocalKeyService::ephemeral().unwrap(),
            std::sync::Arc::new(s),
        );
        v.set_email(&PlayerId::new("pg-carol"), "carol@example.com")
            .unwrap();
        let attacker = store_no_truncate();
        let dump: Vec<Row> = attacker
            .with(|c| c.query("SELECT * FROM pii_records", &[]))
            .unwrap();
        assert!(!dump.is_empty());
        for row in dump {
            let sealed: Vec<u8> = row.get("sealed");
            let wrapped: String = row.get("wrapped_key");
            assert!(!sealed.windows(5).any(|w| w == b"carol") && !wrapped.contains("carol"));
        }
    }
}
