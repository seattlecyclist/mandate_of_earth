//! State hashing for replay checks. A fast word-at-a-time hash, not a
//! cryptographic one: tamper-evidence comes from the match server signing
//! logs. Its job is to detect any divergence between two runs.

use crate::fixed::Fx;
use crate::rng::mix;

/// Incremental 64-bit hasher over integers.
#[derive(Debug, Clone)]
pub struct StateHasher(u64);

impl Default for StateHasher {
    fn default() -> Self {
        StateHasher(0x6d61_6e64_6174_6531) // "mandate1"
    }
}

impl StateHasher {
    /// Add a word.
    pub fn u64(&mut self, w: u64) {
        self.0 = mix(self.0 ^ w).wrapping_add(0x9e37_79b9_7f4a_7c15);
    }
    /// Add a signed word.
    pub fn i64(&mut self, w: i64) {
        self.u64(w as u64);
    }
    /// Add a fixed-point value.
    pub fn fx(&mut self, v: Fx) {
        self.u64(v.0 as u64);
    }
    /// Add a slice of fixed-point values, length first.
    pub fn fxs(&mut self, v: &[Fx]) {
        self.u64(v.len() as u64);
        for x in v {
            self.fx(*x);
        }
    }
    /// Add bytes, length first.
    pub fn bytes(&mut self, b: &[u8]) {
        self.u64(b.len() as u64);
        for c in b.chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            self.u64(u64::from_le_bytes(w));
        }
    }
    /// Finish.
    pub fn finish(&self) -> u64 {
        mix(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_length_matter() {
        let h = |f: &dyn Fn(&mut StateHasher)| {
            let mut s = StateHasher::default();
            f(&mut s);
            s.finish()
        };
        assert_ne!(
            h(&|s| {
                s.u64(1);
                s.u64(2)
            }),
            h(&|s| {
                s.u64(2);
                s.u64(1)
            })
        );
        assert_ne!(h(&|s| s.bytes(b"ab")), h(&|s| s.bytes(b"ab\0")));
        assert_eq!(h(&|s| s.fx(Fx::ONE)), h(&|s| s.fx(Fx::ONE)));
    }
}
