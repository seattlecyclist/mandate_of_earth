//! Approval tokens: the server-side rule that an agent can draft but never post.
//!
//! A token is issued only when the human approves an exact text. It is bound to
//! one player, one platform and the SHA-256 of that text (which includes the
//! invite link), lives 15 minutes, and works once. Only a hash of the token is
//! stored. A token presented with the wrong player, platform or text is burned,
//! so a stolen token cannot be probed with variations.

use crate::clock::Clock;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use mandate_types::{Error, PlayerId, Result};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// How long an approval stays valid.
pub const APPROVAL_TTL_SECS: u64 = 15 * 60;

/// What an approval is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// The approving player.
    pub player: PlayerId,
    /// Lowercase platform name, such as `"bluesky"`.
    pub platform: String,
    /// SHA-256 of the exact approved text.
    pub text_hash: [u8; 32],
    /// Unix seconds after which the grant is void.
    pub expires_at: u64,
}

/// Persistence for grants, keyed by the hash of the token. Must make `take` atomic.
pub trait GrantStore: Send + Sync {
    /// Save a grant under `key`.
    fn put(&self, key: [u8; 32], grant: Grant) -> Result<()>;
    /// Remove and return the grant under `key`, if any. Atomic: two callers never both get it.
    fn take(&self, key: &[u8; 32]) -> Result<Option<Grant>>;
}

/// In-memory store, for tests and single-process use.
#[derive(Debug, Default)]
pub struct MemoryGrants(Mutex<HashMap<[u8; 32], Grant>>);

impl GrantStore for MemoryGrants {
    fn put(&self, key: [u8; 32], grant: Grant) -> Result<()> {
        self.0.lock().map_err(poisoned)?.insert(key, grant);
        Ok(())
    }
    fn take(&self, key: &[u8; 32]) -> Result<Option<Grant>> {
        Ok(self.0.lock().map_err(poisoned)?.remove(key))
    }
}

fn poisoned<T>(_: T) -> Error {
    Error::Internal("grant store poisoned".into())
}

/// Issues and checks approval tokens.
pub struct Approvals {
    store: Arc<dyn GrantStore>,
    clock: Arc<dyn Clock>,
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p);
    }
    h.finalize().into()
}

fn text_hash(text: &str) -> [u8; 32] {
    hash(&[b"moe-approved-text-v1", text.as_bytes()])
}

fn token_key(token: &str) -> [u8; 32] {
    hash(&[b"moe-approval-token-v1", token.as_bytes()])
}

impl Approvals {
    /// Build over a grant store and clock.
    pub fn new(store: Arc<dyn GrantStore>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    /// Record the human's approval of `text` and return the token. Call this
    /// only from the path where the human pressed Approve; no agent tool may reach it.
    pub fn issue(&self, player: &PlayerId, platform: &str, text: &str) -> Result<String> {
        if text.trim().is_empty() {
            return Err(Error::Invalid("empty post".into()));
        }
        let mut raw = [0u8; 32];
        getrandom::getrandom(&mut raw).map_err(|e| Error::Internal(format!("rng: {e}")))?;
        let token = URL_SAFE_NO_PAD.encode(raw);
        let grant = Grant {
            player: player.clone(),
            platform: platform.to_ascii_lowercase(),
            text_hash: text_hash(text),
            expires_at: self.clock.now() + APPROVAL_TTL_SECS,
        };
        self.store.put(token_key(&token), grant)?;
        Ok(token)
    }

    /// Spend a token for exactly this player, platform and text. Burns the token
    /// whatever the outcome, so each token gets one try.
    pub fn consume(
        &self,
        token: &str,
        player: &PlayerId,
        platform: &str,
        text: &str,
    ) -> Result<()> {
        let deny = || Error::Forbidden("invalid approval token".into());
        let g = self.store.take(&token_key(token))?.ok_or_else(deny)?;
        let ok = g.expires_at > self.clock.now()
            && g.player == *player
            && g.platform == platform.to_ascii_lowercase()
            && g.text_hash == text_hash(text);
        if ok {
            Ok(())
        } else {
            Err(deny())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;

    fn setup() -> (Approvals, Arc<ManualClock>, PlayerId) {
        let clock = Arc::new(ManualClock::new(1_000));
        let a = Approvals::new(Arc::new(MemoryGrants::default()), clock.clone());
        (a, clock, PlayerId::new("p1"))
    }

    #[test]
    fn exact_text_works_once() {
        let (a, _, p) = setup();
        let t = a
            .issue(&p, "bluesky", "join me https://x.invalid/i/1")
            .unwrap();
        assert!(a
            .consume(&t, &p, "bluesky", "join me https://x.invalid/i/1")
            .is_ok());
        assert!(a
            .consume(&t, &p, "bluesky", "join me https://x.invalid/i/1")
            .is_err());
    }

    #[test]
    fn changed_text_voids_and_burns() {
        let (a, _, p) = setup();
        let t = a.issue(&p, "x", "hello").unwrap();
        assert!(a.consume(&t, &p, "x", "hello!").is_err());
        assert!(a.consume(&t, &p, "x", "hello").is_err());
    }

    #[test]
    fn bound_to_player_and_platform() {
        let (a, _, p) = setup();
        let t = a.issue(&p, "x", "hi").unwrap();
        assert!(a.consume(&t, &PlayerId::new("p2"), "x", "hi").is_err());
        let t = a.issue(&p, "x", "hi").unwrap();
        assert!(a.consume(&t, &p, "bluesky", "hi").is_err());
    }

    #[test]
    fn expires_after_fifteen_minutes() {
        let (a, c, p) = setup();
        let t = a.issue(&p, "x", "hi").unwrap();
        c.advance(APPROVAL_TTL_SECS);
        assert!(a.consume(&t, &p, "x", "hi").is_err());
        let t = a.issue(&p, "x", "hi").unwrap();
        c.advance(APPROVAL_TTL_SECS - 1);
        assert!(a.consume(&t, &p, "x", "hi").is_ok());
    }

    #[test]
    fn unknown_token_and_empty_text_rejected() {
        let (a, _, p) = setup();
        assert!(a.consume("nope", &p, "x", "hi").is_err());
        assert!(a.issue(&p, "x", "  ").is_err());
    }

    #[test]
    fn tokens_are_unique() {
        let (a, _, p) = setup();
        assert_ne!(
            a.issue(&p, "x", "hi").unwrap(),
            a.issue(&p, "x", "hi").unwrap()
        );
    }
}
