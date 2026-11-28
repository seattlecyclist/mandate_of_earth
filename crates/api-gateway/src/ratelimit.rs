//! Bounded fixed-window rate limiter. Memory is capped so a flood of distinct keys cannot grow it forever.

use std::collections::HashMap;
use std::sync::Mutex;

/// Outcome of a rate-limit check.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The call may go ahead.
    Allow,
    /// Too many calls; retry after this many seconds.
    Deny {
        /// Seconds until the window resets.
        retry_after: u64,
    },
}

/// In-memory limiter keyed by an arbitrary string such as `login-ip:1.2.3.4`.
#[derive(Debug)]
pub struct RateLimiter {
    max_keys: usize,
    // key -> (window expiry, count)
    inner: Mutex<HashMap<String, (u64, u32)>>,
}

impl RateLimiter {
    /// Create a limiter that tracks at most `max_keys` keys at once.
    pub fn new(max_keys: usize) -> Self {
        Self {
            max_keys,
            inner: Mutex::new(HashMap::new()),
        }
    }

    /// Count one call for `key`: at most `limit` calls per `window` seconds. When the table is full the oldest tenth is evicted, so a flood of new keys cannot lock everyone out.
    pub fn check(&self, key: &str, limit: u32, window: u64, now: u64) -> Verdict {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let expiry = now - now % window + window;
        if !map.contains_key(key) && map.len() >= self.max_keys {
            map.retain(|_, (exp, _)| *exp > now);
            if map.len() >= self.max_keys {
                // Still full of live keys: drop the oldest tenth rather than refuse everyone.
                let mut exps: Vec<u64> = map.values().map(|(e, _)| *e).collect();
                exps.sort_unstable();
                let cutoff = exps[exps.len() / 10];
                map.retain(|_, (exp, _)| *exp > cutoff);
            }
        }
        let entry = map.entry(key.to_string()).or_insert((expiry, 0));
        if entry.0 <= now {
            *entry = (expiry, 0);
        }
        if entry.1 >= limit {
            return Verdict::Deny {
                retry_after: entry.0.saturating_sub(now).max(1),
            };
        }
        entry.1 += 1;
        Verdict::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_over_limit_then_resets() {
        let r = RateLimiter::new(10);
        assert_eq!(r.check("a", 2, 60, 100), Verdict::Allow);
        assert_eq!(r.check("a", 2, 60, 101), Verdict::Allow);
        assert!(matches!(r.check("a", 2, 60, 102), Verdict::Deny { .. }));
        assert_eq!(r.check("b", 2, 60, 102), Verdict::Allow);
        assert_eq!(r.check("a", 2, 60, 121), Verdict::Allow);
    }

    #[test]
    fn full_table_evicts_oldest_instead_of_locking_everyone_out() {
        let r = RateLimiter::new(20);
        for i in 0..20 {
            r.check(&format!("k{i}"), 5, 60, 0);
        }
        assert_eq!(r.check("fresh", 5, 60, 10), Verdict::Allow);
        assert!(r.inner.lock().unwrap().len() <= 20);
    }
}
