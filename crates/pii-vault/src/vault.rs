//! The vault: ties a [`KeyService`] and a [`RecordStore`] together.

use mandate_types::services::PiiVault;
use mandate_types::PlayerId;
use zeroize::Zeroizing;

use crate::envelope::{aad, open, seal};
use crate::{normalize_email, BlindIndex, Field, KeyService, Record, RecordStore, VaultError};

/// Envelope-encrypted personal data store.
pub struct Vault<K, S> {
    keys: K,
    store: S,
}

impl<K: KeyService, S: RecordStore> Vault<K, S> {
    /// Build a vault over a key service and a store.
    pub fn new(keys: K, store: S) -> Self {
        Self { keys, store }
    }

    /// The key service, for maintenance such as token renewal.
    pub fn keys(&self) -> &K {
        &self.keys
    }

    fn index(&self, field: &Field, canonical: &str) -> Result<BlindIndex, VaultError> {
        // Domain-separate by field so one value never matches across fields.
        let mut input = field.name().into_bytes();
        input.push(0);
        input.extend_from_slice(canonical.as_bytes());
        self.keys.blind_index(&input)
    }

    fn put(
        &self,
        player: &PlayerId,
        field: Field,
        value: &[u8],
        index: Option<BlindIndex>,
    ) -> Result<(), VaultError> {
        let (dek, wrapped_key) = self.keys.generate_data_key()?;
        let sealed = seal(&dek, &aad(&player.0, &field.name()), value)?;
        self.store.put(Record {
            player: player.clone(),
            field,
            index,
            wrapped_key,
            sealed,
        })
    }

    fn read(
        &self,
        player: &PlayerId,
        field: &Field,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        let Some(rec) = self.store.get(player, field)? else {
            return Ok(None);
        };
        let dek = self.keys.unwrap_data_key(&rec.wrapped_key)?;
        open(&dek, &aad(&player.0, &field.name()), &rec.sealed).map(Some)
    }

    /// Encrypt and store a player's email, replacing any previous one.
    /// Returns its blind index.
    pub fn set_email(&self, player: &PlayerId, email: &str) -> Result<BlindIndex, VaultError> {
        let email = Zeroizing::new(normalize_email(email)?);
        let ix = self.index(&Field::Email, &email)?;
        self.put(player, Field::Email, email.as_bytes(), Some(ix))?;
        Ok(ix)
    }

    /// Owner of an email, if any. Never decrypts anything.
    pub fn owner_of_email(&self, email: &str) -> Result<Option<PlayerId>, VaultError> {
        let email = Zeroizing::new(normalize_email(email)?);
        self.store
            .find(&Field::Email, &self.index(&Field::Email, &email)?)
    }

    /// Decrypt a player's email, for sending verification or recovery mail.
    pub fn email_of(&self, player: &PlayerId) -> Result<Option<Zeroizing<String>>, VaultError> {
        self.read(player, &Field::Email)?
            .map(|b| {
                String::from_utf8(b.to_vec())
                    .map(Zeroizing::new)
                    .map_err(|_| VaultError::Decrypt)
            })
            .transpose()
    }

    /// Encrypt and store a social platform OAuth token (no index).
    pub fn set_social_token(
        &self,
        player: &PlayerId,
        platform: &str,
        token: &[u8],
    ) -> Result<(), VaultError> {
        if platform.is_empty()
            || platform.len() > 32
            || !platform.bytes().all(|b| b.is_ascii_lowercase())
        {
            return Err(VaultError::Invalid("platform"));
        }
        self.put(player, Field::SocialToken(platform.into()), token, None)
    }

    /// Decrypt a social platform token.
    pub fn social_token(
        &self,
        player: &PlayerId,
        platform: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        self.read(player, &Field::SocialToken(platform.into()))
    }

    /// Re-wrap every stored data key under the newest KEK version, in batches.
    /// Run after rotating the KEK; safe to re-run and to run while serving,
    /// because each swap only applies if the record was not rewritten meanwhile.
    /// Returns how many keys were re-wrapped.
    pub fn rewrap_all(&self, batch: usize) -> Result<usize, VaultError> {
        let (mut after, mut done) = (None, 0);
        loop {
            let page = self.store.list_wrapped(after.as_ref(), batch.max(1))?;
            let Some((p, f, _)) = page.last() else {
                return Ok(done);
            };
            after = Some((p.clone(), f.name()));
            for (player, field, old) in page {
                let new = self.keys.rewrap_data_key(&old)?;
                if self.store.swap_wrapped(&player, &field, &old, new)? {
                    done += 1;
                }
            }
        }
    }

    /// Crypto-shred a player: delete every record and its wrapped data key.
    /// Returns how many records were destroyed.
    pub fn forget_player(&self, player: &PlayerId) -> Result<usize, VaultError> {
        self.store.delete_player(player)
    }
}

impl<K: KeyService, S: RecordStore> PiiVault for Vault<K, S> {
    fn store_email(&self, player: &PlayerId, email: &str) -> mandate_types::Result<String> {
        Ok(self.set_email(player, email)?.to_hex())
    }

    fn find_by_email(&self, email: &str) -> mandate_types::Result<Option<PlayerId>> {
        Ok(self.owner_of_email(email)?)
    }

    fn email_of(&self, player: &PlayerId) -> mandate_types::Result<Option<String>> {
        Ok(Vault::email_of(self, player)?.map(|e| e.to_string()))
    }

    fn store_social_token(
        &self,
        player: &PlayerId,
        platform: &str,
        token: &str,
    ) -> mandate_types::Result<()> {
        Ok(self.set_social_token(player, platform, token.as_bytes())?)
    }

    fn social_token(
        &self,
        player: &PlayerId,
        platform: &str,
    ) -> mandate_types::Result<Option<String>> {
        Vault::social_token(self, player, platform)?
            .map(|t| String::from_utf8(t.to_vec()).map_err(|_| VaultError::Decrypt.into()))
            .transpose()
    }

    fn forget_player(&self, player: &PlayerId) -> mandate_types::Result<u64> {
        Ok(Vault::forget_player(self, player)? as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LocalKeyService, MemoryStore};

    fn vault() -> Vault<LocalKeyService, MemoryStore> {
        Vault::new(
            LocalKeyService::ephemeral().unwrap(),
            MemoryStore::default(),
        )
    }

    fn p(s: &str) -> PlayerId {
        PlayerId::new(s)
    }

    #[test]
    fn email_round_trip_and_lookup() {
        let v = vault();
        v.set_email(&p("alice"), "Alice@Example.com").unwrap();
        assert_eq!(
            v.email_of(&p("alice")).unwrap().unwrap().as_str(),
            "alice@example.com"
        );
        assert_eq!(
            v.owner_of_email(" ALICE@example.com").unwrap(),
            Some(p("alice"))
        );
        assert_eq!(v.owner_of_email("bob@example.com").unwrap(), None);
    }

    #[test]
    fn stored_bytes_hold_no_plaintext() {
        let store = MemoryStore::default();
        let v = Vault::new(LocalKeyService::ephemeral().unwrap(), store);
        v.set_email(&p("alice"), "alice@example.com").unwrap();
        let rec = v.store.get(&p("alice"), &Field::Email).unwrap().unwrap();
        let dump = format!("{rec:?}");
        assert!(!dump.contains("alice@"), "{dump}");
        assert!(!rec.sealed.windows(5).any(|w| w == b"alice"));
    }

    #[test]
    fn duplicate_email_is_refused_but_owner_may_reset() {
        let v = vault();
        v.set_email(&p("alice"), "a@x.com").unwrap();
        assert_eq!(
            v.set_email(&p("bob"), "A@X.com").unwrap_err(),
            VaultError::Conflict
        );
        v.set_email(&p("alice"), "a@x.com").unwrap();
        v.set_email(&p("alice"), "new@x.com").unwrap();
        assert_eq!(
            v.owner_of_email("a@x.com").unwrap(),
            None,
            "old index released"
        );
    }

    #[test]
    fn swapped_rows_do_not_decrypt() {
        let v = vault();
        v.set_email(&p("alice"), "a@x.com").unwrap();
        v.set_email(&p("bob"), "b@x.com").unwrap();
        // An attacker with database write access moves Bob's row onto Alice.
        let mut bob = v.store.get(&p("bob"), &Field::Email).unwrap().unwrap();
        bob.player = p("alice");
        bob.index = None;
        v.store.put(bob).unwrap();
        assert_eq!(v.email_of(&p("alice")).unwrap_err(), VaultError::Decrypt);
    }

    #[test]
    fn forget_player_shreds_everything() {
        let v = vault();
        v.set_email(&p("alice"), "a@x.com").unwrap();
        v.set_social_token(&p("alice"), "bluesky", b"tok").unwrap();
        v.set_email(&p("bob"), "b@x.com").unwrap();
        assert_eq!(v.forget_player(&p("alice")).unwrap(), 2);
        assert_eq!(v.email_of(&p("alice")).unwrap(), None);
        assert_eq!(v.social_token(&p("alice"), "bluesky").unwrap(), None);
        assert_eq!(v.owner_of_email("a@x.com").unwrap(), None);
        assert!(v.email_of(&p("bob")).unwrap().is_some());
    }

    #[test]
    fn social_tokens_round_trip_and_validate_platform() {
        let v = vault();
        v.set_social_token(&p("alice"), "bluesky", b"secret-token")
            .unwrap();
        assert_eq!(
            &v.social_token(&p("alice"), "bluesky").unwrap().unwrap()[..],
            b"secret-token"
        );
        assert!(v.set_social_token(&p("alice"), "Blue Sky", b"t").is_err());
    }

    #[test]
    fn trait_errors_do_not_leak_email() {
        let v = vault();
        v.store_email(&p("alice"), "a@x.com").unwrap();
        let err = v.store_email(&p("bob"), "a@x.com").unwrap_err();
        assert!(!err.to_string().contains("a@x.com"));
        assert_eq!(v.find_by_email("a@x.com").unwrap(), Some(p("alice")));
    }

    #[test]
    fn rewrap_all_keeps_every_record_readable() {
        let v = vault();
        for i in 0..7 {
            v.set_email(&p(&format!("p{i}")), &format!("u{i}@x.com"))
                .unwrap();
        }
        v.set_social_token(&p("p3"), "bluesky", b"tok").unwrap();
        let before = v
            .store
            .get(&p("p3"), &Field::Email)
            .unwrap()
            .unwrap()
            .wrapped_key;
        assert_eq!(v.rewrap_all(3).unwrap(), 8);
        let after = v
            .store
            .get(&p("p3"), &Field::Email)
            .unwrap()
            .unwrap()
            .wrapped_key;
        assert_ne!(before, after);
        for i in 0..7 {
            let e = v.email_of(&p(&format!("p{i}"))).unwrap().unwrap();
            assert_eq!(e.as_str(), format!("u{i}@x.com"));
        }
        assert_eq!(
            &v.social_token(&p("p3"), "bluesky").unwrap().unwrap()[..],
            b"tok"
        );
    }

    #[test]
    fn swap_does_not_clobber_a_concurrent_write() {
        let v = vault();
        v.set_email(&p("a"), "a@x.com").unwrap();
        let stale = v
            .store
            .get(&p("a"), &Field::Email)
            .unwrap()
            .unwrap()
            .wrapped_key;
        v.set_email(&p("a"), "b@x.com").unwrap(); // new data key written meanwhile
        let swapped = v
            .store
            .swap_wrapped(&p("a"), &Field::Email, &stale, stale.clone())
            .unwrap();
        assert!(!swapped);
        assert_eq!(v.email_of(&p("a")).unwrap().unwrap().as_str(), "b@x.com");
    }

    #[test]
    fn trait_surface_round_trips() {
        let v = vault();
        let d: &dyn PiiVault = &v;
        d.store_email(&p("alice"), "a@x.com").unwrap();
        d.store_social_token(&p("alice"), "bluesky", "tok").unwrap();
        assert_eq!(d.email_of(&p("alice")).unwrap().as_deref(), Some("a@x.com"));
        assert_eq!(
            d.social_token(&p("alice"), "bluesky").unwrap().as_deref(),
            Some("tok")
        );
        assert_eq!(d.forget_player(&p("alice")).unwrap(), 2);
        assert_eq!(d.email_of(&p("alice")).unwrap(), None);
    }
}
