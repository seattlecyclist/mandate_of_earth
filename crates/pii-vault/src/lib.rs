//! Encrypted store for personal data (workstream H).
//!
//! Every record (an email, a social OAuth token) is encrypted with its own
//! random AES-256-GCM data key. That data key is wrapped by a key-encrypting
//! key that never leaves the [`KeyService`] (OpenBao transit in production),
//! so a dump of the PII database alone decrypts nothing. Lookups by email use
//! an HMAC blind index whose key also lives in the key service. Deleting a
//! player deletes their wrapped data keys, which shreds their ciphertext.
//!
//! The ciphertext is bound to its owner and field through AEAD associated
//! data, so rows cannot be swapped between players in the database.

mod client;
mod envelope;
mod error;
mod keys;
mod normalize;
mod openbao;
mod pg;
pub mod secret;
pub mod server;
mod store;
pub mod tls;
mod vault;

pub use client::HttpVault;
pub use error::VaultError;
pub use keys::{BlindIndex, DataKey, KeyService, LocalKeyService, WrappedKey};
pub use normalize::normalize_email;
pub use openbao::{OpenBaoConfig, OpenBaoKeyService};
pub use pg::PgStore;
pub use store::{Field, MemoryStore, Record, RecordStore};
pub use vault::Vault;
