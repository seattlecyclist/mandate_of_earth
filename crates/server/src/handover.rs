//! One process owns the running matches at a time, so a deploy can swap
//! containers without losing a match (deploy/RUNBOOK.md, "Deploys during a
//! match").
//!
//! Ownership is a Postgres session advisory lock. A new process starts
//! serving at once (healthy, so Kamal can switch traffic to it), asks the
//! current owner to hand over by stamping the `moe_handover` row, and waits
//! for the lock. The owner sees the request (or gets SIGTERM), drains its
//! matches (open moments frozen with their time left, everything saved),
//! closes its journal and releases the lock; the new process then reloads the
//! house ledger, resumes the matches and starts ticking rooms. If the owner
//! dies instead, its connection drops and the lock frees itself.

use std::sync::mpsc;
use std::time::Duration;

use postgres::{Client, NoTls};

/// The lock's key: "moe-game" in ASCII.
const KEY: i64 = 0x6d6f_652d_6761_6d65;
/// How often the owner looks for a handover request, and a waiter for the lock.
const POLL: Duration = Duration::from_millis(250);

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS moe_handover (
    id           INT PRIMARY KEY CHECK (id = 1),
    requested_at TIMESTAMPTZ NOT NULL,
    build        TEXT NOT NULL CHECK (length(build) <= 64)
)";

fn db(e: postgres::Error) -> String {
    format!("handover: {}", e.code().map(|c| c.code()).unwrap_or("io"))
}

/// This process owns the matches until it lets go.
pub struct Owner {
    requested: tokio::sync::watch::Receiver<bool>,
    release: mpsc::Sender<()>,
    released: mpsc::Receiver<()>,
}

impl std::fmt::Debug for Owner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Owner")
    }
}

/// Become the owner: ask any current owner to hand over, then wait (as long
/// as it takes) for the lock. Blocking; run it off the async runtime. `build`
/// names this process in the request row, for the logs.
pub fn take(url: &str, build: &str) -> Result<Owner, String> {
    let mut c = Client::connect(url, NoTls).map_err(db)?;
    c.batch_execute(SCHEMA).map_err(db)?;
    let build: String = build.chars().take(64).collect();
    let mut asked = false;
    loop {
        let got: bool = c
            .query_one("SELECT pg_try_advisory_lock($1)", &[&KEY])
            .map_err(db)?
            .get(0);
        if got {
            break;
        }
        if !asked {
            c.execute(
                "INSERT INTO moe_handover (id, requested_at, build) VALUES (1, now(), $1)
                 ON CONFLICT (id) DO UPDATE SET requested_at = now(), build = EXCLUDED.build",
                &[&build],
            )
            .map_err(db)?;
            asked = true;
        }
        std::thread::sleep(POLL);
    }
    // Requests from before now were for an earlier owner.
    let since: std::time::SystemTime = c.query_one("SELECT now()", &[]).map_err(db)?.get(0);
    let (tx, requested) = tokio::sync::watch::channel(false);
    let (release, rx) = mpsc::channel();
    let (done, released) = mpsc::channel();
    std::thread::Builder::new()
        .name("moe-owner".into())
        .spawn(move || hold(c, since, tx, rx, done))
        .map_err(|e| e.to_string())?;
    Ok(Owner {
        requested,
        release,
        released,
    })
}

/// Keep the lock's connection; flag requests newer than `since`; unlock on release.
fn hold(
    mut c: Client,
    since: std::time::SystemTime,
    tx: tokio::sync::watch::Sender<bool>,
    rx: mpsc::Receiver<()>,
    done: mpsc::Sender<()>,
) {
    loop {
        match rx.recv_timeout(POLL) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let asked = c
            .query_opt(
                "SELECT 1 FROM moe_handover WHERE id = 1 AND requested_at > $1",
                &[&since],
            )
            .map(|r| r.is_some());
        match asked {
            Ok(true) => {
                tx.send_replace(true);
            }
            Ok(false) => {}
            // The lock lives on this connection; if it is gone, so is the lock,
            // and the matches must stop here before another process resumes them.
            Err(_) if c.is_closed() => {
                tx.send_replace(true);
            }
            Err(_) => {}
        }
    }
    let _ = c.execute("SELECT pg_advisory_unlock($1)", &[&KEY]);
    drop(c);
    let _ = done.send(());
}

impl Owner {
    /// Becomes true when another process asks to take over (or the lock's
    /// connection is lost).
    pub fn requested(&self) -> tokio::sync::watch::Receiver<bool> {
        self.requested.clone()
    }

    /// Let go of the lock. Call only after the matches are drained and the
    /// journal closed. Blocking, briefly.
    pub fn release(self) {
        let _ = self.release.send(());
        let _ = self.released.recv_timeout(Duration::from_secs(5));
    }
}
