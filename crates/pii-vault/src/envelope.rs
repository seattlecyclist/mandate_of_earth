//! AES-256-GCM sealing of one record under its own data key.
//!
//! Layout: `version (1) || nonce (12) || ciphertext+tag`. The associated data
//! names the owner and field, so a ciphertext only opens as the record it was
//! written as.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use zeroize::Zeroizing;

use crate::{DataKey, VaultError};

const VERSION: u8 = 1;

/// Associated data binding a ciphertext to `(player, field)`. Length
/// prefixes keep distinct pairs from ever producing the same bytes.
pub(crate) fn aad(player: &str, field: &str) -> Vec<u8> {
    let mut v = b"moe-pii:v1".to_vec();
    for part in [player, field] {
        v.extend_from_slice(&(part.len() as u32).to_be_bytes());
        v.extend_from_slice(part.as_bytes());
    }
    v
}

pub(crate) fn seal(key: &DataKey, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|_| VaultError::KeyService("rng".into()))?;
    let ct = Aes256Gcm::new((&key.0).into())
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| VaultError::Invalid("encrypt"))?;
    let mut out = Vec::with_capacity(13 + ct.len());
    out.push(VERSION);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub(crate) fn open(
    key: &DataKey,
    aad: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    if sealed.len() < 1 + 12 + 16 || sealed[0] != VERSION {
        return Err(VaultError::Decrypt);
    }
    Aes256Gcm::new((&key.0).into())
        .decrypt(
            Nonce::from_slice(&sealed[1..13]),
            Payload {
                msg: &sealed[13..],
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| VaultError::Decrypt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tamper_detection() {
        let k = DataKey::random().unwrap();
        let ad = aad("p1", "email");
        let mut s = seal(&k, &ad, b"a@b.co").unwrap();
        assert_eq!(&open(&k, &ad, &s).unwrap()[..], b"a@b.co");
        assert!(open(&k, &aad("p2", "email"), &s).is_err(), "other owner");
        assert!(
            open(&DataKey::random().unwrap(), &ad, &s).is_err(),
            "other key"
        );
        let last = s.len() - 1;
        s[last] ^= 1;
        assert!(open(&k, &ad, &s).is_err(), "flipped bit");
        assert!(open(&k, &ad, &[1, 2, 3]).is_err(), "truncated");
    }

    #[test]
    fn aad_is_unambiguous() {
        assert_ne!(aad("ab", "c"), aad("a", "bc"));
    }
}
