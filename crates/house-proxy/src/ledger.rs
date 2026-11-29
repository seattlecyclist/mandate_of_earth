//! The fund ledger: reserve before a call, settle after, per-match metering, kill switch.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use mandate_types::MatchId;
use serde::{Deserialize, Serialize};

use crate::backend::Usage;
use crate::config::{Bucket, Config, Model};
use crate::Request;

/// Source of the current UTC day number (days since the Unix epoch).
pub trait Clock: Send + Sync {
    /// Today's day number.
    fn day(&self) -> u64;
}

/// Wall clock.
#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn day(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() / 86_400)
    }
}

/// Why a call was refused (and answered by a scripted persona instead).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum Denied {
    /// Kill switch is on.
    #[error("kill switch on")]
    KillSwitch,
    /// The $100 total would be exceeded.
    #[error("total fund exhausted")]
    TotalCap,
    /// The bucket would be exceeded.
    #[error("bucket exhausted")]
    BucketCap,
    /// The daily cap would be exceeded.
    #[error("daily cap reached")]
    DailyCap,
    /// This match has spent its share.
    #[error("per-match cap reached")]
    MatchCap,
    /// This account used its starter matches.
    #[error("starter limit reached")]
    StarterLimit,
    /// The prompt is larger than allowed.
    #[error("prompt too large")]
    PromptTooLarge,
    /// The backend failed.
    #[error("backend error")]
    BackendError,
    /// The model answered with nothing usable (cost still counted), or its seat keeps doing so.
    #[error("empty model reply")]
    EmptyReply,
}

/// Held funds for an in-flight call.
#[derive(Debug)]
pub struct Reservation(u64);

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct State {
    total_spent: u64,
    bucket_spent: BTreeMap<String, u64>,
    day: u64,
    day_spent: u64,
    match_spent: BTreeMap<String, u64>,
    starter_matches: BTreeMap<String, BTreeSet<String>>,
    held: u64,
    held_bucket: BTreeMap<String, u64>,
    held_match: BTreeMap<String, u64>,
    tokens: [u64; 4],
    calls: u64,
    fallbacks: BTreeMap<String, u64>,
}

/// Serializable ledger state, saved so a restart does not reset spend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot(State);

/// Read-only view of spend, for the site's "fund remaining" figure and alerts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Micro-dollars spent in total.
    pub total_spent: u64,
    /// Micro-dollars left in the fund.
    pub fund_remaining: u64,
    /// Micro-dollars spent today.
    pub day_spent: u64,
    /// Calls billed.
    pub calls: u64,
    /// Share of input tokens served from cache, in percent (0 when nothing was sent).
    pub cache_hit_percent: u64,
    /// Scripted fallbacks used.
    pub fallbacks: u64,
}

/// The ledger. Thread-safe.
pub struct Ledger {
    cfg: Arc<Config>,
    clock: Arc<dyn Clock>,
    kill: AtomicBool,
    st: Mutex<State>,
}

impl std::fmt::Debug for Ledger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ledger")
            .field("kill", &self.kill.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

fn key(b: Bucket) -> String {
    format!("{b:?}")
}

fn cost(cfg: &Config, m: Model, u: &Usage) -> u64 {
    let p = cfg.prices(m);
    let per_m = |tokens: u64, price: u64| (tokens * price).div_ceil(1_000_000);
    per_m(u.input, p.input)
        + per_m(u.output, p.output)
        + per_m(u.cache_read, p.cache_read)
        + per_m(u.cache_write, p.cache_write)
}

impl Ledger {
    pub(crate) fn new(cfg: Arc<Config>, clock: Arc<dyn Clock>) -> Self {
        let st = State {
            day: clock.day(),
            ..State::default()
        };
        Self {
            cfg,
            clock,
            kill: AtomicBool::new(false),
            st: Mutex::new(st),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A poisoned lock only means another thread panicked mid-update; counters stay usable.
        self.st
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn roll(&self, s: &mut State) {
        let d = self.clock.day();
        if d != s.day {
            s.day = d;
            s.day_spent = 0;
        }
    }

    /// Turn the kill switch on or off. On: every house seat uses scripted personas.
    pub fn set_kill_switch(&self, on: bool) {
        self.kill.store(on, Ordering::SeqCst);
    }

    /// Whether the kill switch is on.
    pub fn kill_switch(&self) -> bool {
        self.kill.load(Ordering::SeqCst)
    }

    /// Micro-dollars left in the $100 fund (spent plus held counts as gone).
    pub fn fund_remaining(&self) -> u64 {
        let s = self.lock();
        self.cfg.total_cap.saturating_sub(s.total_spent + s.held)
    }

    /// Micro-dollars a match has spent.
    pub fn match_spend(&self, id: &MatchId) -> u64 {
        self.lock().match_spent.get(&id.0).copied().unwrap_or(0)
    }

    /// Micro-dollars a bucket has spent.
    pub fn bucket_spend(&self, b: Bucket) -> u64 {
        self.lock().bucket_spent.get(&key(b)).copied().unwrap_or(0)
    }

    /// Summary figures.
    pub fn report(&self) -> Report {
        let mut s = self.lock();
        self.roll(&mut s);
        let in_total = s.tokens[0] + s.tokens[2] + s.tokens[3];
        Report {
            total_spent: s.total_spent,
            fund_remaining: self.cfg.total_cap.saturating_sub(s.total_spent + s.held),
            day_spent: s.day_spent,
            calls: s.calls,
            cache_hit_percent: (s.tokens[2] * 100).checked_div(in_total).unwrap_or(0),
            fallbacks: s.fallbacks.values().sum(),
        }
    }

    /// Save state.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot(self.lock().clone())
    }

    pub(crate) fn restore(&self, snap: Snapshot) {
        let mut st = snap.0;
        st.held = 0;
        st.held_bucket.clear();
        st.held_match.clear();
        *self.lock() = st;
    }

    pub(crate) fn reserve(
        &self,
        req: &Request,
        m: Model,
        max_out: u32,
    ) -> Result<Reservation, Denied> {
        if self.kill_switch() {
            return Err(Denied::KillSwitch);
        }
        if req.prompt.len() > self.cfg.max_prompt_bytes {
            return Err(Denied::PromptTooLarge);
        }
        // Worst case: every prompt byte is a fresh-input token (tokens never exceed bytes).
        let worst = cost(
            &self.cfg,
            m,
            &Usage {
                input: req.prompt.len() as u64,
                output: u64::from(max_out),
                ..Usage::default()
            },
        );
        let mut s = self.lock();
        self.roll(&mut s);
        let bk = key(req.bucket);
        let bucket_used = s.bucket_spent.get(&bk).copied().unwrap_or(0)
            + s.held_bucket.get(&bk).copied().unwrap_or(0);
        let mk = &req.match_id.0;
        let match_used = s.match_spent.get(mk).copied().unwrap_or(0)
            + s.held_match.get(mk).copied().unwrap_or(0);
        if s.total_spent + s.held + worst > self.cfg.total_cap {
            return Err(Denied::TotalCap);
        }
        if bucket_used + worst > self.cfg.bucket_cap(req.bucket) {
            return Err(Denied::BucketCap);
        }
        if s.day_spent + s.held + worst > self.cfg.daily_cap {
            return Err(Denied::DailyCap);
        }
        if match_used + worst > self.cfg.per_match_cap {
            return Err(Denied::MatchCap);
        }
        if req.bucket == Bucket::Starter {
            let Some(acct) = &req.account else {
                return Err(Denied::StarterLimit);
            };
            let seen = s.starter_matches.entry(acct.0.clone()).or_default();
            if !seen.contains(mk) && seen.len() >= self.cfg.starter_matches_per_account as usize {
                return Err(Denied::StarterLimit);
            }
            seen.insert(mk.clone());
        }
        s.held += worst;
        *s.held_bucket.entry(bk).or_default() += worst;
        *s.held_match.entry(mk.clone()).or_default() += worst;
        Ok(Reservation(worst))
    }

    fn unhold(s: &mut State, r: &Reservation, req: &Request) {
        s.held = s.held.saturating_sub(r.0);
        if let Some(v) = s.held_bucket.get_mut(&key(req.bucket)) {
            *v = v.saturating_sub(r.0);
        }
        if let Some(v) = s.held_match.get_mut(&req.match_id.0) {
            *v = v.saturating_sub(r.0);
        }
    }

    pub(crate) fn release(&self, r: Reservation, req: &Request) {
        Self::unhold(&mut self.lock(), &r, req);
    }

    pub(crate) fn settle(&self, r: Reservation, req: &Request, m: Model, u: &Usage) -> u64 {
        // Never bill more than was reserved: the reservation is the proven worst case.
        let c = cost(&self.cfg, m, u).min(r.0);
        let mut s = self.lock();
        Self::unhold(&mut s, &r, req);
        s.total_spent += c;
        s.day_spent += c;
        *s.bucket_spent.entry(key(req.bucket)).or_default() += c;
        *s.match_spent.entry(req.match_id.0.clone()).or_default() += c;
        s.tokens[0] += u.input;
        s.tokens[1] += u.output;
        s.tokens[2] += u.cache_read;
        s.tokens[3] += u.cache_write;
        s.calls += 1;
        c
    }

    pub(crate) fn note_fallback(&self, _id: &MatchId, why: Denied) {
        *self.lock().fallbacks.entry(format!("{why:?}")).or_default() += 1;
    }
}
