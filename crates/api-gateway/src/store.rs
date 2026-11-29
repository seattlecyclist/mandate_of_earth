//! Login tokens and sessions. Only SHA-256 hashes of secrets are stored, so a memory or DB leak yields nothing usable.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use mandate_types::PlayerId;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) type Hash = [u8; 32];

/// The store is full of live entries; refuse rather than grow without bound.
#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

struct LoginToken {
    email: String,
    expires: u64,
}
struct Session {
    player: PlayerId,
    expires: u64,
}

#[derive(Default)]
struct Inner {
    tokens: HashMap<Hash, LoginToken>,
    sessions: HashMap<Hash, Session>,
}

/// In-memory store with hard caps. A Postgres-backed one can replace it behind the same methods.
pub struct Store {
    cap: usize,
    inner: Mutex<Inner>,
}

pub(crate) fn hash(secret: &str) -> Hash {
    Sha256::digest(secret.as_bytes()).into()
}

/// 32 random bytes as 43 base64url characters.
pub fn random_secret() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("OS randomness unavailable");
    URL_SAFE_NO_PAD.encode(b)
}

impl Store {
    /// Create a store holding at most `cap` live tokens and `cap` live sessions.
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            inner: Mutex::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Mint a single-use login token for `email`.
    pub fn issue_token(&self, email: &str, ttl: u64, now: u64) -> Result<String, Busy> {
        let mut g = self.lock();
        if g.tokens.len() >= self.cap {
            g.tokens.retain(|_, t| t.expires > now);
            if g.tokens.len() >= self.cap {
                return Err(Busy);
            }
        }
        let secret = random_secret();
        g.tokens.insert(
            hash(&secret),
            LoginToken {
                email: email.to_string(),
                expires: now + ttl,
            },
        );
        Ok(secret)
    }

    /// Redeem a login token. It is removed whether or not it has expired, so it works at most once.
    pub fn consume_token(&self, secret: &str, now: u64) -> Option<String> {
        let t = self.lock().tokens.remove(&hash(secret))?;
        (t.expires > now).then_some(t.email)
    }

    /// Start a session for `player`.
    pub fn create_session(&self, player: &PlayerId, ttl: u64, now: u64) -> Result<String, Busy> {
        let mut g = self.lock();
        if g.sessions.len() >= self.cap {
            g.sessions.retain(|_, s| s.expires > now);
            if g.sessions.len() >= self.cap {
                return Err(Busy);
            }
        }
        let secret = random_secret();
        g.sessions.insert(
            hash(&secret),
            Session {
                player: player.clone(),
                expires: now + ttl,
            },
        );
        Ok(secret)
    }

    /// The player behind a session secret, if it is live.
    pub fn session(&self, secret: &str, now: u64) -> Option<PlayerId> {
        let g = self.lock();
        let s = g.sessions.get(&hash(secret))?;
        (s.expires > now).then(|| s.player.clone())
    }

    /// Put back a session read from the database at startup.
    pub fn restore_session(&self, id: Hash, player: PlayerId, expires: u64) {
        self.lock().sessions.insert(id, Session { player, expires });
    }

    /// End a session.
    pub fn revoke(&self, secret: &str) {
        self.lock().sessions.remove(&hash(secret));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_single_use_and_expires() {
        let s = Store::new(10);
        let t = s.issue_token("a@x.com", 900, 100).unwrap();
        assert_eq!(s.consume_token(&t, 200).as_deref(), Some("a@x.com"));
        assert_eq!(s.consume_token(&t, 200), None);
        let t = s.issue_token("a@x.com", 900, 100).unwrap();
        assert_eq!(s.consume_token(&t, 1000), None);
    }

    #[test]
    fn sessions_expire_and_revoke() {
        let s = Store::new(10);
        let p = PlayerId::new("p");
        let k = s.create_session(&p, 100, 0).unwrap();
        assert_eq!(s.session(&k, 50), Some(p));
        assert_eq!(s.session(&k, 100), None);
        let k = s.create_session(&PlayerId::new("q"), 100, 0).unwrap();
        s.revoke(&k);
        assert_eq!(s.session(&k, 1), None);
    }

    #[test]
    fn full_store_refuses() {
        let s = Store::new(1);
        s.issue_token("a@x.com", 900, 0).unwrap();
        assert_eq!(s.issue_token("b@x.com", 900, 1), Err(Busy));
    }
}
