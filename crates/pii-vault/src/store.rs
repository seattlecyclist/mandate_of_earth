//! Storage of sealed records. Production stores live in a database that only
//! `pii-vault` can reach, separate from game data.

use std::collections::HashMap;
use std::sync::Mutex;

use mandate_types::PlayerId;

use crate::{BlindIndex, VaultError, WrappedKey};

/// Which personal field a record holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Field {
    /// Sign-in and recovery email. Has a blind index.
    Email,
    /// An OAuth token for a social platform, such as `"bluesky"`.
    SocialToken(String),
}

impl Field {
    /// Stable name, used in associated data and as the database column value.
    pub fn name(&self) -> String {
        match self {
            Field::Email => "email".into(),
            Field::SocialToken(p) => format!("social:{p}"),
        }
    }

    /// Inverse of [`Field::name`].
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "email" => Some(Field::Email),
            _ => name
                .strip_prefix("social:")
                .map(|p| Field::SocialToken(p.into())),
        }
    }
}

/// One encrypted record as stored. Holds nothing usable without the key service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Owner.
    pub player: PlayerId,
    /// Field held.
    pub field: Field,
    /// Lookup index, for fields that are looked up by value.
    pub index: Option<BlindIndex>,
    /// The record's data key, wrapped by the key service.
    pub wrapped_key: WrappedKey,
    /// `envelope::seal` output.
    pub sealed: Vec<u8>,
}

/// Persistence for sealed records.
pub trait RecordStore: Send + Sync {
    /// Insert or replace the `(player, field)` record. Must fail with
    /// [`VaultError::Conflict`], atomically, when its index belongs to
    /// another player's record of the same field.
    fn put(&self, record: Record) -> Result<(), VaultError>;
    /// Fetch the `(player, field)` record.
    fn get(&self, player: &PlayerId, field: &Field) -> Result<Option<Record>, VaultError>;
    /// Find the owner of an index for a field.
    fn find(&self, field: &Field, index: &BlindIndex) -> Result<Option<PlayerId>, VaultError>;
    /// Delete every record of a player, returning how many went.
    fn delete_player(&self, player: &PlayerId) -> Result<usize, VaultError>;
}

type Rows = HashMap<(PlayerId, Field), Record>;

/// In-memory store for tests and local development.
#[derive(Default)]
pub struct MemoryStore {
    rows: Mutex<Rows>,
}

impl MemoryStore {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Rows>, VaultError> {
        self.rows
            .lock()
            .map_err(|_| VaultError::Store("poisoned".into()))
    }
}

impl RecordStore for MemoryStore {
    fn put(&self, record: Record) -> Result<(), VaultError> {
        let mut rows = self.lock()?;
        if let Some(ix) = &record.index {
            let taken = rows.values().any(|r| {
                r.field == record.field && r.index.as_ref() == Some(ix) && r.player != record.player
            });
            if taken {
                return Err(VaultError::Conflict);
            }
        }
        rows.insert((record.player.clone(), record.field.clone()), record);
        Ok(())
    }

    fn get(&self, player: &PlayerId, field: &Field) -> Result<Option<Record>, VaultError> {
        Ok(self.lock()?.get(&(player.clone(), field.clone())).cloned())
    }

    fn find(&self, field: &Field, index: &BlindIndex) -> Result<Option<PlayerId>, VaultError> {
        Ok(self
            .lock()?
            .values()
            .find(|r| &r.field == field && r.index.as_ref() == Some(index))
            .map(|r| r.player.clone()))
    }

    fn delete_player(&self, player: &PlayerId) -> Result<usize, VaultError> {
        let mut rows = self.lock()?;
        let before = rows.len();
        rows.retain(|(p, _), _| p != player);
        Ok(before - rows.len())
    }
}

impl<S: RecordStore + ?Sized> RecordStore for std::sync::Arc<S> {
    fn put(&self, record: Record) -> Result<(), VaultError> {
        (**self).put(record)
    }
    fn get(&self, player: &PlayerId, field: &Field) -> Result<Option<Record>, VaultError> {
        (**self).get(player, field)
    }
    fn find(&self, field: &Field, index: &BlindIndex) -> Result<Option<PlayerId>, VaultError> {
        (**self).find(field, index)
    }
    fn delete_player(&self, player: &PlayerId) -> Result<usize, VaultError> {
        (**self).delete_player(player)
    }
}
