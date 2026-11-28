//! Rate limiter in fixed memory: a count-min sketch with per-process random hash keys.
//!
//! A table of per-client entries has two bad failure modes under flood: refuse new clients (everyone locked out)
//! or evict old ones (an attacker resets their own counters). A sketch has neither. Memory never grows, nothing is
//! evicted, and a flood of fresh keys only adds a little noise: a key is denied only when the *smallest* of its
//! cells has reached the limit, so a victim is wrongly limited only if every one of their cells is saturated.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::Mutex;

const ROWS: usize = 4;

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

/// Limiter keyed by an arbitrary string such as `login-ip:1.2.3.4`.
pub struct RateLimiter {
    width: usize,
    hashers: [RandomState; ROWS],
    // ROWS * width cells of (window expiry, count)
    cells: Mutex<Vec<(u64, u32)>>,
}

impl RateLimiter {
    /// `width` cells per row (memory is `4 * width * 16` bytes). 2^16 (4 MB) keeps limits exact up to tens of thousands of distinct clients per window and degrades gracefully beyond.
    pub fn new(width: usize) -> Self {
        let width = width.max(1);
        Self {
            width,
            hashers: std::array::from_fn(|_| RandomState::new()),
            cells: Mutex::new(vec![(0, 0); ROWS * width]),
        }
    }

    /// Count one call for `key`: at most `limit` calls per `window` seconds.
    pub fn check(&self, key: &str, limit: u32, window: u64, now: u64) -> Verdict {
        let expiry = now - now % window + window;
        let idx: [usize; ROWS] = std::array::from_fn(|r| {
            r * self.width + (self.hashers[r].hash_one(key) as usize) % self.width
        });
        let mut cells = self.cells.lock().unwrap_or_else(|e| e.into_inner());
        for &i in &idx {
            if cells[i].0 <= now {
                cells[i] = (expiry, 0);
            }
        }
        let min = idx.iter().map(|&i| cells[i].1).min().unwrap_or(0);
        if min >= limit {
            let reset = idx
                .iter()
                .filter(|&&i| cells[i].1 == min)
                .map(|&i| cells[i].0)
                .min()
                .unwrap_or(expiry);
            return Verdict::Deny {
                retry_after: reset.saturating_sub(now).max(1),
            };
        }
        // Conservative update: only the cells at the minimum grow, which keeps noise from other keys low.
        for &i in &idx {
            if cells[i].1 == min {
                cells[i].1 += 1;
            }
        }
        Verdict::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_over_limit_then_resets() {
        let r = RateLimiter::new(1024);
        assert_eq!(r.check("a", 2, 60, 100), Verdict::Allow);
        assert_eq!(r.check("a", 2, 60, 101), Verdict::Allow);
        assert!(matches!(r.check("a", 2, 60, 102), Verdict::Deny { .. }));
        assert_eq!(r.check("b", 2, 60, 102), Verdict::Allow);
        assert_eq!(r.check("a", 2, 60, 121), Verdict::Allow);
    }

    #[test]
    fn flooding_fresh_keys_neither_resets_nor_locks_anyone_out() {
        let r = RateLimiter::new(1 << 16);
        for _ in 0..3 {
            r.check("attacker", 3, 900, 10);
        }
        assert!(matches!(
            r.check("attacker", 3, 900, 11),
            Verdict::Deny { .. }
        ));
        // Far more distinct keys than cells per row.
        for i in 0..100_000 {
            r.check(&format!("flood{i}"), 3, 900, 12);
        }
        assert!(
            matches!(r.check("attacker", 3, 900, 13), Verdict::Deny { .. }),
            "exhausted key must stay limited"
        );
        assert_eq!(
            r.check("victim", 3, 900, 13),
            Verdict::Allow,
            "a fresh client is still served"
        );
    }
}
