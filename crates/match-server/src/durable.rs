//! Running matches survive a restart (a deploy or a crash). Every running match
//! keeps one sealed snapshot in a [`LiveStore`]: its room, the engine log so
//! far (seed plus every input, in order), the moment records, statements,
//! house seat budgets and the public event list. A new process rebuilds each
//! match by replaying its own engine log, which is pure and deterministic, so
//! the resumed match plays on exactly as it would have.
//!
//! Snapshots are written off the match's task by one writer thread that keeps
//! only the newest snapshot per match, so a slow database never slows a match.
//! Each is signed with the log key under its own domain ("moe-live"), so a row
//! changed in the database is refused on load rather than played. A row is
//! deleted once the match's signed log is stored; nothing else lives on.
//!
//! Personal data: a snapshot holds the seats' opaque account ids (needed to
//! give each player their seat back), never an email or name, and the
//! public civ names, charters and statements players chose to send.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mandate_agents::budget::SeatBudget;
use mandate_engine::{Due, MatchLog};
use mandate_types::{Error, Event, MatchId, MomentKind, PlayerId, Result, SeatId, Ticket};
use postgres::{Client, NoTls};
use serde::{Deserialize, Serialize};

use crate::live::{Answer, Frozen};
use crate::log::{MomentRecord, SignedLog, Signer};
use crate::rooms::{SavedLobby, Started};

/// Snapshot format version. A process refuses snapshots from another version.
pub const SAVED_VERSION: u32 = 1;
/// Largest sealed snapshot, in bytes.
pub const MAX_SAVED_BYTES: usize = 4 << 20;

/// Everything a running match needs to carry on in another process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    /// [`SAVED_VERSION`].
    pub v: u32,
    /// The room as it started: id, country, seed and seats.
    pub started: Started,
    /// Engine log so far; `None` before the first season.
    pub log: Option<MatchLog>,
    /// Moment records so far.
    pub moments: Vec<MomentRecord>,
    /// Each seat's latest public statement.
    pub statements: BTreeMap<SeatId, String>,
    /// Moments opened so far.
    pub k: u32,
    /// House seats' spend and moment counts, by bloc.
    pub budgets: BTreeMap<u8, SeatBudget>,
    /// Each player bloc's latest "what your call did" line.
    pub last_call: BTreeMap<u8, (u32, String)>,
    /// Directives waiting for a seat's next moment.
    pub directives: BTreeMap<SeatId, String>,
    /// The event list, so every cursor means the same event after a restart.
    pub events: Vec<Event>,
    /// A moment round cut short by a handover, carried on with its time left.
    #[serde(default)]
    pub round: Option<FrozenRound>,
}

/// A moment round frozen mid window, so the next process carries it on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrozenRound {
    /// Propose or respond.
    pub kind: MomentKind,
    /// Why each seat's moment was due (the whole moment).
    pub why: BTreeMap<u8, Due>,
    /// The seats in this round.
    pub blocs: BTreeMap<u8, Due>,
    /// Player windows still open.
    pub open: BTreeMap<u8, Frozen>,
    /// House seats' answers, already paid for: (answer, source, cost).
    pub house: BTreeMap<u8, (Option<Answer>, String, u64)>,
}

/// Where sealed snapshots live. Calls may block; only the journal's writer
/// thread and start-up call them.
pub trait LiveStore: Send + Sync {
    /// Insert or replace a match's sealed snapshot.
    fn put(&self, id: &MatchId, sealed: &str) -> Result<()>;
    /// Delete a match's snapshot (its signed log is stored).
    fn remove(&self, id: &MatchId) -> Result<()>;
    /// Every stored snapshot.
    fn all(&self) -> Result<Vec<(MatchId, String)>>;
}

/// In-memory store for tests: "restarting" is building a new server on it.
#[derive(Debug, Default)]
pub struct MemoryLive(Mutex<BTreeMap<MatchId, String>>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl LiveStore for MemoryLive {
    fn put(&self, id: &MatchId, sealed: &str) -> Result<()> {
        lock(&self.0).insert(id.clone(), sealed.to_owned());
        Ok(())
    }
    fn remove(&self, id: &MatchId) -> Result<()> {
        lock(&self.0).remove(id);
        Ok(())
    }
    fn all(&self) -> Result<Vec<(MatchId, String)>> {
        Ok(lock(&self.0)
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    }
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS match_live (
    match_id   TEXT PRIMARY KEY CHECK (length(match_id) <= 128),
    sealed     TEXT NOT NULL CHECK (length(sealed) <= 4194304),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
)";

/// Postgres store: one row per running match, parameterised queries only.
pub struct PgLive {
    client: Arc<Mutex<Client>>,
}

impl std::fmt::Debug for PgLive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PgLive")
    }
}

fn db(e: postgres::Error) -> Error {
    Error::Internal(format!(
        "live store: {}",
        e.code().map(|c| c.code()).unwrap_or("io")
    ))
}

impl PgLive {
    /// Connect and create the table if needed. The URL comes from the
    /// server's environment, never from source.
    pub fn connect(url: &str) -> Result<PgLive> {
        let mut client = Client::connect(url, NoTls).map_err(db)?;
        client.batch_execute(SCHEMA).map_err(db)?;
        Ok(PgLive {
            client: Arc::new(Mutex::new(client)),
        })
    }

    /// Share the log store's connection (and create the table if needed),
    /// so a deploy overlap of two processes stays inside the role's limit.
    pub fn sharing(logs: &crate::store::PgStore) -> Result<PgLive> {
        lock(&logs.client).batch_execute(SCHEMA).map_err(db)?;
        Ok(PgLive {
            client: logs.client.clone(),
        })
    }
}

impl LiveStore for PgLive {
    fn put(&self, id: &MatchId, sealed: &str) -> Result<()> {
        if sealed.len() > MAX_SAVED_BYTES || id.0.len() > 128 {
            return Err(Error::Limit("snapshot too large".into()));
        }
        lock(&self.client)
            .execute(
                "INSERT INTO match_live (match_id, sealed) VALUES ($1, $2)
                 ON CONFLICT (match_id) DO UPDATE SET sealed = EXCLUDED.sealed, updated_at = now()",
                &[&id.0, &sealed],
            )
            .map_err(db)?;
        Ok(())
    }
    fn remove(&self, id: &MatchId) -> Result<()> {
        lock(&self.client)
            .execute("DELETE FROM match_live WHERE match_id = $1", &[&id.0])
            .map_err(db)?;
        Ok(())
    }
    fn all(&self) -> Result<Vec<(MatchId, String)>> {
        let rows = lock(&self.client)
            .query("SELECT match_id, sealed FROM match_live", &[])
            .map_err(db)?;
        Ok(rows
            .iter()
            .map(|r| (MatchId::new(r.get::<_, String>(0)), r.get(1)))
            .collect())
    }
}

/// The row holding the lobby. Match ids never start with `~`.
pub const LOBBY_ROW: &str = "~lobby";

/// The lobby as saved: upcoming rooms and the running play-now matches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedRooms {
    /// [`SAVED_VERSION`].
    pub v: u32,
    /// Upcoming rooms.
    pub lobby: SavedLobby,
    /// Play-now matches still running: (match, player, ticket).
    pub instant: Vec<(MatchId, PlayerId, Ticket)>,
}

/// Seal a snapshot: JSON, signed under the "moe-live" domain.
pub fn seal(signer: &Signer, s: &Saved) -> Result<String> {
    seal_any(signer, s)
}

/// Seal the lobby row like a snapshot.
pub fn seal_rooms(signer: &Signer, s: &SavedRooms) -> Result<String> {
    seal_any(signer, s)
}

fn seal_any(signer: &Signer, s: &impl Serialize) -> Result<String> {
    let body = serde_json::to_string(s).map_err(|e| Error::Internal(e.to_string()))?;
    let sealed = serde_json::to_string(&signer.sign_live(body))
        .map_err(|e| Error::Internal(e.to_string()))?;
    if sealed.len() > MAX_SAVED_BYTES {
        return Err(Error::Limit("snapshot too large".into()));
    }
    Ok(sealed)
}

/// Check a sealed snapshot's size, signature and version, then parse it.
/// Untrusted input: the database is not trusted to be unchanged.
pub fn unseal(signer: &Signer, sealed: &str) -> Result<Saved> {
    if sealed.len() > MAX_SAVED_BYTES {
        return Err(Error::Limit("snapshot too large".into()));
    }
    let signed: SignedLog =
        serde_json::from_str(sealed).map_err(|e| Error::Invalid(format!("snapshot: {e}")))?;
    let body = signer.verify_live(&signed)?;
    let s: Saved =
        serde_json::from_str(body).map_err(|e| Error::Invalid(format!("snapshot: {e}")))?;
    if s.v != SAVED_VERSION {
        return Err(Error::Invalid(format!("snapshot version {}", s.v)));
    }
    Ok(s)
}

enum Op {
    Put(String),
    Remove,
}

#[derive(Default)]
struct Queue {
    pending: BTreeMap<MatchId, Op>,
    busy: bool,
    closed: bool,
}

struct Inner {
    store: Arc<dyn LiveStore>,
    q: Mutex<Queue>,
    cv: Condvar,
    drain: tokio::sync::watch::Sender<bool>,
}

/// The snapshot writer: one thread, newest snapshot per match wins. Cheap to
/// clone. After [`Journal::close`] nothing more is written, so a process that
/// has handed its matches over can never overwrite the new owner's rows.
#[derive(Clone)]
pub struct Journal(Arc<Inner>);

impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Journal")
    }
}

/// How long a failed write waits before it is tried again.
const RETRY: Duration = Duration::from_secs(1);

impl Journal {
    /// A journal writing to `store` from its own thread.
    pub fn new(store: Arc<dyn LiveStore>) -> Journal {
        let j = Journal(Arc::new(Inner {
            store,
            q: Mutex::new(Queue::default()),
            cv: Condvar::new(),
            drain: tokio::sync::watch::Sender::new(false),
        }));
        let w = j.0.clone();
        std::thread::Builder::new()
            .name("moe-journal".into())
            .spawn(move || write_loop(&w))
            .expect("journal thread");
        j
    }

    /// Ask every match on this journal to stop at its next safe point and
    /// save itself (open windows frozen with their time left) for the next process.
    pub fn start_drain(&self) {
        self.0.drain.send_replace(true);
    }

    /// Becomes true when a drain starts.
    pub fn draining(&self) -> tokio::sync::watch::Receiver<bool> {
        self.0.drain.subscribe()
    }

    /// Queue a sealed snapshot, replacing any older one not yet written.
    pub fn put(&self, id: &MatchId, sealed: String) {
        self.queue(id, Op::Put(sealed));
    }

    /// Queue a match's removal (its signed log is stored).
    pub fn remove(&self, id: &MatchId) {
        self.queue(id, Op::Remove);
    }

    fn queue(&self, id: &MatchId, op: Op) {
        let mut q = lock(&self.0.q);
        if q.closed {
            return;
        }
        q.pending.insert(id.clone(), op);
        self.0.cv.notify_all();
    }

    /// Wait until everything queued is written, or `timeout`. True when done.
    pub fn flush(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        let mut q = lock(&self.0.q);
        while !q.pending.is_empty() || q.busy {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            q = self
                .0
                .cv
                .wait_timeout(q, left.min(Duration::from_millis(50)))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    /// Flush, then refuse every later write. Returns whether the flush finished.
    pub fn close(&self, timeout: Duration) -> bool {
        let done = self.flush(timeout);
        lock(&self.0.q).closed = true;
        self.0.cv.notify_all();
        done
    }

    /// Every stored snapshot that unseals, plus how many were refused.
    pub fn load(&self, signer: &Signer) -> Result<(Vec<Saved>, usize)> {
        let mut ok = Vec::new();
        let mut bad = 0;
        for (id, sealed) in self.0.store.all()? {
            if id.0.starts_with('~') {
                continue;
            }
            match unseal(signer, &sealed) {
                Ok(s) if s.started.id == id => ok.push(s),
                _ => bad += 1,
            }
        }
        Ok((ok, bad))
    }

    /// The saved lobby, if there is one and it unseals.
    pub fn load_rooms(&self, signer: &Signer) -> Result<Option<SavedRooms>> {
        let Some((_, sealed)) = self
            .0
            .store
            .all()?
            .into_iter()
            .find(|(id, _)| id.0 == LOBBY_ROW)
        else {
            return Ok(None);
        };
        if sealed.len() > MAX_SAVED_BYTES {
            return Err(Error::Limit("lobby too large".into()));
        }
        let signed: SignedLog =
            serde_json::from_str(&sealed).map_err(|e| Error::Invalid(format!("lobby: {e}")))?;
        let r: SavedRooms = serde_json::from_str(signer.verify_live(&signed)?)
            .map_err(|e| Error::Invalid(format!("lobby: {e}")))?;
        if r.v != SAVED_VERSION {
            return Err(Error::Invalid(format!("lobby version {}", r.v)));
        }
        Ok(Some(r))
    }
}

fn write_loop(w: &Inner) {
    loop {
        let (id, op) = {
            let mut q = lock(&w.q);
            loop {
                if q.closed {
                    // Handed over: what is left belongs to the next owner.
                    q.pending.clear();
                    q.busy = false;
                    w.cv.notify_all();
                    return;
                }
                if let Some((id, op)) = q.pending.pop_first() {
                    q.busy = true;
                    break (id, op);
                }
                q = w.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let r = match &op {
            Op::Put(s) => w.store.put(&id, s),
            Op::Remove => w.store.remove(&id),
        };
        let mut q = lock(&w.q);
        q.busy = false;
        if let Err(Error::Internal(_)) = r {
            // Keep it unless something newer arrived meanwhile, and back off.
            q.pending.entry(id).or_insert(op);
            w.cv.notify_all();
            drop(q);
            std::thread::sleep(RETRY);
            continue;
        }
        w.cv.notify_all();
    }
}
