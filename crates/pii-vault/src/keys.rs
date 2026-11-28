//! The key service boundary. Production uses OpenBao transit; tests and local
//! development use [`LocalKeyService`].

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::VaultError;

/// A plaintext 256-bit data key. Zeroed on drop, never printed.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct DataKey(pub(crate) [u8; 32]);

impl DataKey {
    /// Wrap raw key bytes (from a key service response).
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// A fresh random key from the OS RNG.
    pub fn random() -> Result<Self, VaultError> {
        let mut k = [0u8; 32];
        getrandom::getrandom(&mut k).map_err(|_| VaultError::KeyService("rng".into()))?;
        Ok(Self(k))
    }
}

impl std::fmt::Debug for DataKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataKey(<redacted>)")
    }
}

/// A data key encrypted by the key-encrypting key, safe to store.
/// The format belongs to the key service (OpenBao uses `vault:v1:...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedKey(pub String);

/// HMAC-SHA256 of a canonical value, used to look records up without
/// decrypting. Equal inputs give equal indexes, so it is only used for
/// high-entropy-enough identifiers like email, never for short secrets.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlindIndex(pub [u8; 32]);

impl BlindIndex {
    /// Lowercase hex, the opaque form handed to other services.
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl std::fmt::Debug for BlindIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BlindIndex({}…)", &self.to_hex()[..8])
    }
}

/// Holds the key-encrypting key and the blind-index key. Neither key ever
/// leaves the service; callers only see wrapped keys and HMAC outputs.
pub trait KeyService: Send + Sync {
    /// Create a new data key, returning it in plaintext and wrapped.
    fn generate_data_key(&self) -> Result<(DataKey, WrappedKey), VaultError>;
    /// Unwrap a stored data key.
    fn unwrap_data_key(&self, wrapped: &WrappedKey) -> Result<DataKey, VaultError>;
    /// HMAC a canonical value with the blind-index key.
    fn blind_index(&self, input: &[u8]) -> Result<BlindIndex, VaultError>;
    /// Re-wrap a stored data key under the newest KEK version, without the
    /// plaintext key leaving the service. Used after a KEK rotation.
    fn rewrap_data_key(&self, wrapped: &WrappedKey) -> Result<WrappedKey, VaultError>;
}

const LOCAL_PREFIX: &str = "local:v1:";

/// In-process key service for tests and local development only.
///
/// Its keys live in this process's memory, so it gives none of the
/// separation that OpenBao gives. Never use it in production.
pub struct LocalKeyService {
    kek: Zeroizing<[u8; 32]>,
    hmac_key: Zeroizing<[u8; 32]>,
}

impl LocalKeyService {
    /// Fresh random keys, gone when the process exits.
    pub fn ephemeral() -> Result<Self, VaultError> {
        Ok(Self::from_keys(DataKey::random()?.0, DataKey::random()?.0))
    }

    /// Fixed keys, for reproducible tests.
    pub fn from_keys(kek: [u8; 32], hmac_key: [u8; 32]) -> Self {
        Self {
            kek: Zeroizing::new(kek),
            hmac_key: Zeroizing::new(hmac_key),
        }
    }

    fn wrap(&self, dek: &DataKey) -> Result<WrappedKey, VaultError> {
        let mut nonce = [0u8; 12];
        getrandom::getrandom(&mut nonce).map_err(|_| VaultError::KeyService("rng".into()))?;
        let ct = Aes256Gcm::new(self.kek.as_ref().into())
            .encrypt(Nonce::from_slice(&nonce), dek.0.as_slice())
            .map_err(|_| VaultError::KeyService("wrap".into()))?;
        let mut blob = nonce.to_vec();
        blob.extend_from_slice(&ct);
        Ok(WrappedKey(format!("{LOCAL_PREFIX}{}", hex(&blob))))
    }
}

impl KeyService for LocalKeyService {
    fn generate_data_key(&self) -> Result<(DataKey, WrappedKey), VaultError> {
        let dek = DataKey::random()?;
        let wrapped = self.wrap(&dek)?;
        Ok((dek, wrapped))
    }

    fn rewrap_data_key(&self, wrapped: &WrappedKey) -> Result<WrappedKey, VaultError> {
        let dek = self.unwrap_data_key(wrapped)?;
        self.wrap(&dek)
    }

    fn unwrap_data_key(&self, wrapped: &WrappedKey) -> Result<DataKey, VaultError> {
        let blob = wrapped
            .0
            .strip_prefix(LOCAL_PREFIX)
            .and_then(unhex)
            .filter(|b| b.len() == 12 + 32 + 16)
            .ok_or(VaultError::Decrypt)?;
        let pt = Zeroizing::new(
            Aes256Gcm::new(self.kek.as_ref().into())
                .decrypt(Nonce::from_slice(&blob[..12]), &blob[12..])
                .map_err(|_| VaultError::Decrypt)?,
        );
        let mut k = [0u8; 32];
        k.copy_from_slice(&pt);
        Ok(DataKey(k))
    }

    fn blind_index(&self, input: &[u8]) -> Result<BlindIndex, VaultError> {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(self.hmac_key.as_ref())
            .map_err(|_| VaultError::KeyService("hmac".into()))?;
        mac.update(input);
        Ok(BlindIndex(mac.finalize().into_bytes().into()))
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_round_trips_and_differs_each_time() {
        let ks = LocalKeyService::ephemeral().unwrap();
        let (a, wa) = ks.generate_data_key().unwrap();
        let (b, wb) = ks.generate_data_key().unwrap();
        assert_ne!(a.0, b.0);
        assert_ne!(wa, wb);
        assert_eq!(ks.unwrap_data_key(&wa).unwrap().0, a.0);
    }

    #[test]
    fn other_kek_cannot_unwrap() {
        let (_, w) = LocalKeyService::ephemeral()
            .unwrap()
            .generate_data_key()
            .unwrap();
        let other = LocalKeyService::ephemeral().unwrap();
        assert_eq!(other.unwrap_data_key(&w).unwrap_err(), VaultError::Decrypt);
        assert!(other
            .unwrap_data_key(&WrappedKey("local:v1:zz".into()))
            .is_err());
    }

    #[test]
    fn blind_index_is_keyed_and_stable() {
        let a = LocalKeyService::from_keys([1; 32], [2; 32]);
        let b = LocalKeyService::from_keys([1; 32], [3; 32]);
        assert_eq!(a.blind_index(b"x").unwrap(), a.blind_index(b"x").unwrap());
        assert_ne!(a.blind_index(b"x").unwrap(), b.blind_index(b"x").unwrap());
    }

    #[test]
    fn secrets_are_redacted_in_debug() {
        assert_eq!(format!("{:?}", DataKey([7; 32])), "DataKey(<redacted>)");
    }
}
