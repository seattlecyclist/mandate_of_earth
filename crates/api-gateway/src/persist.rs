//! Write-behind persistence. Reads (every request checks a session) stay in memory; changes are queued to one
//! writer thread, so no handler ever waits on the database. State is loaded once at start.
//!
//! What is persisted: sessions, passkey credentials, and OAuth refresh families and tokens. Login tokens, one-time codes and challenges live minutes
//! and are not (a gateway restart just means asking for a new link). A crash can lose the last few queued writes.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread::JoinHandle;
use std::time::Duration;

/// One change to durable state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// A session starts: hash of its secret, player id, expiry (unix seconds).
    PutSession([u8; 32], String, u64),
    /// A session ends.
    DelSession([u8; 32]),
    /// A passkey is registered: credential id, player id, SEC1 public key, signature counter.
    PutCred(Vec<u8>, String, Vec<u8>, u32),
    /// A passkey's signature counter moved.
    SetCount(Vec<u8>, u32),
    /// An OAuth grant family starts: family id, player id, client id, expiry.
    PutFamily(String, String, String, u64),
    /// A family is revoked (its refresh tokens go with it).
    DelFamily(String),
    /// A refresh token is issued: hash, family id, expiry.
    PutRefresh([u8; 32], String, u64),
    /// A refresh token was spent (kept so reuse is still detected after a restart).
    UseRefresh([u8; 32]),
}

/// Where operations end up. Runs on the writer thread.
pub trait Backend: Send + 'static {
    /// Apply one operation; an error is logged and the operation dropped.
    fn apply(&mut self, op: Op) -> Result<(), String>;
}

enum Msg {
    Op(Op),
    Flush(SyncSender<()>),
}

/// Handle used by handlers to queue changes.
pub struct Persister {
    tx: SyncSender<Msg>,
    handle: std::sync::Mutex<Option<JoinHandle<()>>>,
}

impl Persister {
    /// Start the writer thread with a bounded queue.
    pub fn spawn(mut backend: impl Backend) -> Self {
        let (tx, rx): (SyncSender<Msg>, Receiver<Msg>) = sync_channel(50_000);
        let handle = std::thread::spawn(move || {
            while let Ok(m) = rx.recv() {
                match m {
                    Msg::Op(op) => {
                        if let Err(e) = backend.apply(op) {
                            eprintln!("persist: write failed ({e})");
                        }
                    }
                    Msg::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        Self {
            tx,
            handle: std::sync::Mutex::new(Some(handle)),
        }
    }

    /// Queue a change. If the writer is hopelessly behind the change is dropped and logged, never waited for.
    pub fn send(&self, op: Op) {
        if self.tx.try_send(Msg::Op(op)).is_err() {
            eprintln!("persist: queue full, change dropped");
        }
    }

    /// Wait until everything queued so far has been written (used on shutdown and in tests).
    pub fn flush(&self) {
        let (done_tx, done_rx) = sync_channel(1);
        if self.tx.send(Msg::Flush(done_tx)).is_ok() {
            let _ = done_rx.recv_timeout(Duration::from_secs(10));
        }
    }

    /// Flush and stop the writer.
    pub fn shutdown(self) {
        self.flush();
        drop(self.tx);
        if let Some(h) = self.handle.lock().ok().and_then(|mut h| h.take()) {
            let _ = h.join();
        }
    }
}
