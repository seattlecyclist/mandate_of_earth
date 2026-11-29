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
    /// The typed-code request issued with this token, if any (spent together).
    req: Option<Hash>,
}

/// A 6-digit code issued with a login token. The person types it into the browser that asked for the link, so
/// it works even when the emailed link opens somewhere else.
struct CodeReq {
    token: Hash,
    /// SHA-256 over the request secret and the code, so a leaked table cannot be searched offline.
    code: Hash,
    attempts: u8,
    expires: u64,
}

/// Wrong guesses allowed per request before it is burned (1 in 200,000 for a six-digit code).
const MAX_ATTEMPTS: u8 = 5;
/// Wrong guesses allowed per address across all its requests, per window. Asking for more links does not buy
/// more guesses at one inbox.
const EMAIL_FAILS: u32 = 5;
const EMAIL_WINDOW: u64 = 900;
/// Wrong guesses allowed server-wide per window. Past it the typed-code path pauses (links keep working), which
/// caps what a botnet spread over many addresses can win: at most this many guesses per window.
const GLOBAL_FAILS: u32 = 100;
const GLOBAL_WINDOW: u64 = 300;
/// Tracked addresses; when full of live entries new ones are refused rather than evicting a lock.
const FAIL_CAP: usize = 100_000;
struct Session {
    player: PlayerId,
    expires: u64,
}

impl Inner {
    /// Count a wrong typed code against its address and against the whole server.
    fn note_fail(&mut self, who: Hash, now: u64) {
        if self.global.1 <= now {
            self.global = (0, now + GLOBAL_WINDOW);
        }
        self.global.0 += 1;
        if self.fails.len() >= FAIL_CAP {
            self.fails.retain(|_, (_, end)| *end > now);
        }
        if self.fails.len() >= FAIL_CAP && !self.fails.contains_key(&who) {
            return;
        }
        let e = self.fails.entry(who).or_insert((0, now + EMAIL_WINDOW));
        if e.1 <= now {
            *e = (0, now + EMAIL_WINDOW);
        }
        e.0 += 1;
    }
}

#[derive(Default)]
struct Inner {
    tokens: HashMap<Hash, LoginToken>,
    reqs: HashMap<Hash, CodeReq>,
    /// Wrong typed codes per address hash: (count, window end).
    fails: HashMap<Hash, (u32, u64)>,
    /// Wrong typed codes server-wide: (count, window end).
    global: (u32, u64),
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

fn code_hash(request: &str, code: &str) -> Hash {
    hash(&format!("code|{request}|{code}"))
}

/// Six digits, uniform (values above the largest multiple of a million are redrawn).
fn random_code() -> String {
    loop {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).expect("OS randomness unavailable");
        let n = u32::from_le_bytes(b);
        if n < 4_294_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
    }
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
                req: None,
            },
        );
        Ok(secret)
    }

    /// Mint a login token plus a typed code bound to a fresh request id: `(token, request, code)`.
    pub fn issue_login(
        &self,
        email: &str,
        ttl: u64,
        now: u64,
    ) -> Result<(String, String, String), Busy> {
        let mut g = self.lock();
        if g.tokens.len() >= self.cap || g.reqs.len() >= self.cap {
            g.tokens.retain(|_, t| t.expires > now);
            g.reqs.retain(|_, r| r.expires > now);
            if g.tokens.len() >= self.cap || g.reqs.len() >= self.cap {
                return Err(Busy);
            }
        }
        let (token, request) = (random_secret(), random_secret());
        let code = random_code();
        let (th, rh) = (hash(&token), hash(&request));
        g.tokens.insert(
            th,
            LoginToken {
                email: email.to_string(),
                expires: now + ttl,
                req: Some(rh),
            },
        );
        g.reqs.insert(
            rh,
            CodeReq {
                token: th,
                code: code_hash(&request, &code),
                attempts: 0,
                expires: now + ttl,
            },
        );
        Ok((token, request, code))
    }

    /// Redeem a typed code. Any failure looks the same to the caller. Five wrong guesses burn the request and
    /// its emailed link; a right guess spends the link too.
    pub fn consume_code(&self, request: &str, code: &str, now: u64) -> Option<String> {
        let mut g = self.lock();
        let rh = hash(request);
        if g.global.1 > now && g.global.0 >= GLOBAL_FAILS {
            return None; // the typed-code path is paused while it is being guessed at
        }
        let r = g.reqs.get(&rh)?;
        let (th, expires, right) = (r.token, r.expires, r.code == code_hash(request, code));
        let who = hash(&g.tokens.get(&th)?.email.to_lowercase());
        if expires <= now {
            g.reqs.remove(&rh);
            g.tokens.remove(&th);
            return None;
        }
        if g.fails
            .get(&who)
            .is_some_and(|&(n, end)| end > now && n >= EMAIL_FAILS)
        {
            return None; // this address has used its guesses for the window
        }
        if !right {
            g.note_fail(who, now);
            let r = g.reqs.get_mut(&rh)?;
            r.attempts += 1;
            if r.attempts >= MAX_ATTEMPTS {
                g.reqs.remove(&rh);
                g.tokens.remove(&th);
            }
            return None;
        }
        g.reqs.remove(&rh);
        let t = g.tokens.remove(&th)?;
        (t.expires > now).then_some(t.email)
    }

    /// Redeem a login token. It is removed whether or not it has expired, so it works at most once.
    pub fn consume_token(&self, secret: &str, now: u64) -> Option<String> {
        let mut g = self.lock();
        let t = g.tokens.remove(&hash(secret))?;
        if let Some(r) = t.req {
            g.reqs.remove(&r);
        }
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
    fn typed_code_is_bound_single_use_and_burns_after_five_misses() {
        let s = Store::new(10);
        let (t, r, c) = s.issue_login("a@x.com", 900, 100).unwrap();
        assert_eq!(c.len(), 6);
        assert!(c.bytes().all(|b| b.is_ascii_digit()));
        // Right code, wrong request: nothing.
        assert_eq!(s.consume_code(&random_secret(), &c, 200), None);
        assert_eq!(s.consume_code(&r, &c, 200).as_deref(), Some("a@x.com"));
        // Spent, and the emailed link died with it.
        assert_eq!(s.consume_code(&r, &c, 200), None);
        assert_eq!(s.consume_token(&t, 200), None);
        // The link spends the code instead.
        let (t, r, c) = s.issue_login("a@x.com", 900, 100).unwrap();
        assert_eq!(s.consume_token(&t, 200).as_deref(), Some("a@x.com"));
        assert_eq!(s.consume_code(&r, &c, 200), None);
        // Five wrong guesses burn the request even if the sixth is right.
        let (t, r, c) = s.issue_login("a@x.com", 900, 100).unwrap();
        let wrong = if c == "000000" { "000001" } else { "000000" };
        for _ in 0..5 {
            assert_eq!(s.consume_code(&r, wrong, 200), None);
        }
        assert_eq!(s.consume_code(&r, &c, 200), None);
        assert_eq!(s.consume_token(&t, 200), None);
        // Expiry.
        let (_, r, c) = s.issue_login("z@x.com", 900, 100).unwrap();
        assert_eq!(s.consume_code(&r, &c, 1000), None);
    }

    #[test]
    fn asking_for_more_links_does_not_buy_more_guesses_at_one_inbox() {
        let s = Store::new(100);
        let wrong = |c: &str| if c == "000000" { "000001" } else { "000000" };
        // Five misses spread over several requests for one address use up its window.
        for _ in 0..3 {
            let (_, r, c) = s.issue_login("v@x.com", 900, 100).unwrap();
            for _ in 0..2 {
                assert_eq!(s.consume_code(&r, wrong(&c), 110), None);
            }
        }
        let (_, r, c) = s.issue_login("v@x.com", 900, 120).unwrap();
        assert_eq!(
            s.consume_code(&r, &c, 130),
            None,
            "locked even with the right code"
        );
        // Other addresses are unaffected, and the lock ends with its window.
        let (_, r, c) = s.issue_login("w@x.com", 900, 120).unwrap();
        assert_eq!(s.consume_code(&r, &c, 130).as_deref(), Some("w@x.com"));
        let (_, r, c) = s.issue_login("v@x.com", 2000, 120).unwrap();
        assert_eq!(s.consume_code(&r, &c, 1100).as_deref(), Some("v@x.com"));
    }

    #[test]
    fn many_addresses_cannot_widen_the_guessing_past_the_global_cap() {
        let s = Store::new(1000);
        let mut handles = vec![];
        for i in 0..40 {
            handles.push(s.issue_login(&format!("u{i}@x.com"), 900, 100).unwrap());
        }
        // 100 wrong guesses (3 each over 34 addresses) trip the server-wide pause.
        for (_, r, c) in handles.iter().take(34) {
            let wrong = if c == "000000" { "000001" } else { "000000" };
            for _ in 0..3 {
                s.consume_code(r, wrong, 110);
            }
        }
        let (_, r, c) = &handles[39];
        assert_eq!(s.consume_code(r, c, 120), None, "paused while guessed at");
        // Links are not affected, and the pause ends.
        let (t, ..) = &handles[38];
        assert!(s.consume_token(t, 120).is_some());
        let (_, r, c) = &handles[37];
        assert_eq!(s.consume_code(r, c, 500).as_deref(), Some("u37@x.com"));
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
