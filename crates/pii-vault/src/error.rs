//! Vault errors. Messages never contain plaintext personal data.

/// Errors from the vault, its key service and its store.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VaultError {
    /// Input was rejected (for example, a malformed email).
    #[error("invalid input: {0}")]
    Invalid(&'static str),
    /// The blind index already belongs to another player.
    #[error("already registered to another player")]
    Conflict,
    /// The key service refused or failed.
    #[error("key service: {0}")]
    KeyService(String),
    /// Decryption failed: wrong key, wrong owner, or tampered data.
    #[error("decryption failed")]
    Decrypt,
    /// The record store failed.
    #[error("store: {0}")]
    Store(String),
}

impl From<VaultError> for mandate_types::Error {
    fn from(e: VaultError) -> Self {
        use mandate_types::Error as E;
        match e {
            VaultError::Invalid(m) => E::Invalid(m.into()),
            VaultError::Conflict => E::Invalid("email already registered".into()),
            // Internal details stay in our logs, not in responses.
            VaultError::KeyService(_) | VaultError::Decrypt | VaultError::Store(_) => {
                E::Internal("vault unavailable".into())
            }
        }
    }
}
