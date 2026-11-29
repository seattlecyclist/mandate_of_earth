//! Postgres backend for [`crate::persist`]: one connection, used by the writer thread (after the startup load).

use crate::persist::{Backend, Op};
use postgres::{Client, NoTls};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS gw_sessions (
    id     bytea  PRIMARY KEY CHECK (length(id) = 32),
    player text   NOT NULL,
    exp    bigint NOT NULL
);
CREATE INDEX IF NOT EXISTS gw_sessions_exp ON gw_sessions (exp);
CREATE TABLE IF NOT EXISTS gw_passkeys (
    id         bytea  PRIMARY KEY,
    player     text   NOT NULL,
    public_key bytea  NOT NULL,
    sign_count bigint NOT NULL
);
CREATE INDEX IF NOT EXISTS gw_passkeys_player ON gw_passkeys (player);
CREATE TABLE IF NOT EXISTS gw_families (
    id        text   PRIMARY KEY,
    player    text   NOT NULL,
    client_id text   NOT NULL,
    exp       bigint NOT NULL
);
CREATE TABLE IF NOT EXISTS gw_refresh (
    id     bytea   PRIMARY KEY CHECK (length(id) = 32),
    family text    NOT NULL REFERENCES gw_families (id) ON DELETE CASCADE,
    used   boolean NOT NULL DEFAULT false,
    exp    bigint  NOT NULL
);
";

/// Live sessions, passkeys and grants read at startup.
#[derive(Default)]
pub struct Snapshot {
    /// (secret hash, player, expiry)
    pub sessions: Vec<([u8; 32], String, u64)>,
    /// (credential id, player, SEC1 public key, signature counter)
    pub passkeys: Vec<(Vec<u8>, String, Vec<u8>, u32)>,
    /// OAuth refresh families and tokens still live.
    pub grants: crate::token::Grant,
}

/// Connection to the gateway's database (`moe`, role `moe_app`).
pub struct PgBackend {
    client: Client,
}

fn err(e: postgres::Error) -> String {
    // SQLSTATE only: never query parameters.
    e.code()
        .map_or("connection".into(), |c| c.code().to_string())
}

impl PgBackend {
    /// Connect over the host-only bridge (no TLS on that hop) and create the schema if needed.
    pub fn connect(url: &str) -> Result<Self, String> {
        let mut client = Client::connect(url, NoTls).map_err(err)?;
        client.batch_execute(SCHEMA).map_err(err)?;
        Ok(Self { client })
    }

    /// Delete what has expired and read what is still live.
    pub fn load(&mut self, now: u64) -> Result<Snapshot, String> {
        let now = now as i64;
        self.client
            .execute("DELETE FROM gw_sessions WHERE exp <= $1", &[&now])
            .map_err(err)?;
        let sessions = self
            .client
            .query("SELECT id, player, exp FROM gw_sessions", &[])
            .map_err(err)?
            .iter()
            .filter_map(|r| {
                Some((
                    r.get::<_, Vec<u8>>(0).try_into().ok()?,
                    r.get(1),
                    r.get::<_, i64>(2) as u64,
                ))
            })
            .collect();
        let passkeys = self
            .client
            .query(
                "SELECT id, player, public_key, sign_count FROM gw_passkeys",
                &[],
            )
            .map_err(err)?
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get::<_, i64>(3) as u32))
            .collect();
        // Cascades to the refresh tokens of expired families.
        self.client
            .execute("DELETE FROM gw_families WHERE exp <= $1", &[&now])
            .map_err(err)?;
        let families = self
            .client
            .query("SELECT id, player, client_id, exp FROM gw_families", &[])
            .map_err(err)?
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get::<_, i64>(3) as u64))
            .collect();
        let refresh = self
            .client
            .query(
                "SELECT id, family, used, exp FROM gw_refresh WHERE exp > $1",
                &[&now],
            )
            .map_err(err)?
            .iter()
            .filter_map(|r| {
                Some((
                    r.get::<_, Vec<u8>>(0).try_into().ok()?,
                    r.get(1),
                    r.get(2),
                    r.get::<_, i64>(3) as u64,
                ))
            })
            .collect();
        let grants = crate::token::Grant { families, refresh };
        Ok(Snapshot {
            sessions,
            passkeys,
            grants,
        })
    }
}

impl Backend for PgBackend {
    fn apply(&mut self, op: Op) -> Result<(), String> {
        match op {
            Op::PutSession(id, player, exp) => self
                .client
                .execute("INSERT INTO gw_sessions (id, player, exp) VALUES ($1, $2, $3) ON CONFLICT (id) DO NOTHING", &[&id.to_vec(), &player, &(exp as i64)]),
            Op::DelSession(id) => self.client.execute("DELETE FROM gw_sessions WHERE id = $1", &[&id.to_vec()]),
            Op::PutCred(id, player, key, count) => self.client.execute(
                "INSERT INTO gw_passkeys (id, player, public_key, sign_count) VALUES ($1, $2, $3, $4) ON CONFLICT (id) DO NOTHING",
                &[&id, &player, &key, &(count as i64)],
            ),
            Op::PutFamily(id, player, client, exp) => self.client.execute(
                "INSERT INTO gw_families (id, player, client_id, exp) VALUES ($1, $2, $3, $4) ON CONFLICT (id) DO NOTHING",
                &[&id, &player, &client, &(exp as i64)],
            ),
            Op::DelFamily(id) => self.client.execute("DELETE FROM gw_families WHERE id = $1", &[&id]),
            Op::PutRefresh(h, family, exp) => self.client.execute(
                "INSERT INTO gw_refresh (id, family, exp) VALUES ($1, $2, $3) ON CONFLICT (id) DO NOTHING",
                &[&h.to_vec(), &family, &(exp as i64)],
            ),
            Op::UseRefresh(h) => self.client.execute("UPDATE gw_refresh SET used = true WHERE id = $1", &[&h.to_vec()]),
            Op::SetCount(id, count) => self.client.execute("UPDATE gw_passkeys SET sign_count = $2 WHERE id = $1", &[&id, &(count as i64)]),
        }
        .map(|_| ())
        .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    //! Run with `MOE_GW_TEST_DATABASE_URL=postgres://...`; skipped otherwise.
    use super::*;

    #[test]
    fn writes_survive_a_reload_and_expired_sessions_are_pruned() {
        let Ok(url) = std::env::var("MOE_GW_TEST_DATABASE_URL") else {
            return;
        };
        let mut b = PgBackend::connect(&url).unwrap();
        b.client
            .batch_execute("TRUNCATE gw_sessions, gw_passkeys, gw_families CASCADE")
            .unwrap();
        b.apply(Op::PutSession([1; 32], "p_a".into(), 500)).unwrap();
        b.apply(Op::PutSession([2; 32], "p_b".into(), 50)).unwrap();
        b.apply(Op::PutSession([3; 32], "p_c".into(), 500)).unwrap();
        b.apply(Op::DelSession([3; 32])).unwrap();
        b.apply(Op::PutCred(vec![9, 9], "p_a".into(), vec![4; 65], 0))
            .unwrap();
        b.apply(Op::SetCount(vec![9, 9], 7)).unwrap();
        b.apply(Op::PutFamily("f1".into(), "p_a".into(), "c1".into(), 900))
            .unwrap();
        b.apply(Op::PutRefresh([5; 32], "f1".into(), 900)).unwrap();
        b.apply(Op::UseRefresh([5; 32])).unwrap();
        b.apply(Op::PutRefresh([6; 32], "f1".into(), 900)).unwrap();
        b.apply(Op::PutFamily("f2".into(), "p_b".into(), "c1".into(), 900))
            .unwrap();
        b.apply(Op::PutRefresh([7; 32], "f2".into(), 900)).unwrap();
        b.apply(Op::DelFamily("f2".into())).unwrap();
        drop(b);
        let snap = PgBackend::connect(&url).unwrap().load(100).unwrap();
        assert_eq!(snap.sessions, vec![([1; 32], "p_a".to_string(), 500)]);
        assert_eq!(
            snap.passkeys,
            vec![(vec![9, 9], "p_a".to_string(), vec![4; 65], 7)]
        );
        assert_eq!(
            snap.grants.families,
            vec![("f1".into(), "p_a".into(), "c1".into(), 900)]
        );
        let mut r = snap.grants.refresh;
        r.sort();
        assert_eq!(
            r,
            vec![
                ([5; 32], "f1".into(), true, 900),
                ([6; 32], "f1".into(), false, 900)
            ]
        );
    }
}
