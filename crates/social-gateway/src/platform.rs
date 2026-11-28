//! Connected-account posting behind a trait, so real platform clients drop in
//! once developer apps exist and tests never touch the network.

use crate::approval::Approvals;
use mandate_types::services::{PiiVault, SocialPoster};
use mandate_types::{Error, PlayerId, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Write-only access to one social platform. It can publish a post and nothing else.
pub trait PlatformClient: Send + Sync {
    /// Publish `text` using the player's OAuth `access_token`; returns the post's URL.
    fn publish(&self, access_token: &str, text: &str) -> Result<String>;
}

/// Records posts instead of sending them.
#[derive(Debug, Default)]
pub struct MockPlatform {
    /// `(access_token, text)` of every post, in order.
    pub posted: Mutex<Vec<(String, String)>>,
}

impl PlatformClient for MockPlatform {
    fn publish(&self, access_token: &str, text: &str) -> Result<String> {
        let mut p = self
            .posted
            .lock()
            .map_err(|_| Error::Internal("mock poisoned".into()))?;
        p.push((access_token.into(), text.into()));
        Ok(format!("https://mock.invalid/post/{}", p.len()))
    }
}

/// The only way the game posts for a player: approval token, then the vault's
/// OAuth token, then the platform client. Implements [`SocialPoster`].
pub struct Gateway {
    approvals: Arc<Approvals>,
    vault: Arc<dyn PiiVault + Send + Sync>,
    clients: HashMap<String, Arc<dyn PlatformClient>>,
}

impl Gateway {
    /// Build with no platforms; add them with [`Gateway::with_platform`].
    pub fn new(approvals: Arc<Approvals>, vault: Arc<dyn PiiVault + Send + Sync>) -> Self {
        Self {
            approvals,
            vault,
            clients: HashMap::new(),
        }
    }

    /// Register a client for a lowercase platform name such as `"bluesky"`.
    pub fn with_platform(mut self, name: &str, client: Arc<dyn PlatformClient>) -> Self {
        self.clients.insert(name.to_ascii_lowercase(), client);
        self
    }
}

impl SocialPoster for Gateway {
    fn post(
        &self,
        player: &PlayerId,
        platform: &str,
        text: &str,
        approval_token: &str,
    ) -> Result<String> {
        let name = platform.to_ascii_lowercase();
        let client = self
            .clients
            .get(&name)
            .ok_or_else(|| Error::Invalid(format!("unsupported platform {name}")))?;
        // Check the connection first so a missing account does not burn the approval.
        let access = self
            .vault
            .social_token(player, &name)?
            .ok_or_else(|| Error::NotFound(format!("no connected {name} account")))?;
        self.approvals
            .consume(approval_token, player, &name, text)?;
        client.publish(&access, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::MemoryGrants;
    use crate::clock::ManualClock;
    use mandate_types::mocks::MockVault;

    /// Vault that holds one token for one player.
    struct OneToken;
    impl PiiVault for OneToken {
        fn store_email(&self, p: &PlayerId, e: &str) -> Result<String> {
            MockVault.store_email(p, e)
        }
        fn find_by_email(&self, e: &str) -> Result<Option<PlayerId>> {
            MockVault.find_by_email(e)
        }
        fn email_of(&self, p: &PlayerId) -> Result<Option<String>> {
            MockVault.email_of(p)
        }
        fn store_social_token(&self, _: &PlayerId, _: &str, _: &str) -> Result<()> {
            Ok(())
        }
        fn social_token(&self, p: &PlayerId, platform: &str) -> Result<Option<String>> {
            Ok((p.0 == "p1" && platform == "bluesky").then(|| "oauth-secret".to_string()))
        }
        fn forget_player(&self, _: &PlayerId) -> Result<u64> {
            Ok(0)
        }
    }

    fn setup() -> (Gateway, Arc<MockPlatform>, Arc<Approvals>) {
        let clock = Arc::new(ManualClock::new(0));
        let store = Arc::new(MemoryGrants::default());
        let mock = Arc::new(MockPlatform::default());
        let gw = Gateway::new(
            Arc::new(Approvals::new(store.clone(), clock.clone())),
            Arc::new(OneToken),
        )
        .with_platform("bluesky", mock.clone())
        .with_platform("x", mock.clone());
        (gw, mock, Arc::new(Approvals::new(store, clock)))
    }

    #[test]
    fn posts_only_approved_text_once() {
        let (gw, mock, ap) = setup();
        let p = PlayerId::new("p1");
        let t = ap.issue(&p, "bluesky", "come play").unwrap();
        assert!(gw.post(&p, "bluesky", "come play!", &t).is_err());
        let t = ap.issue(&p, "bluesky", "come play").unwrap();
        assert!(gw.post(&p, "bluesky", "come play", &t).is_ok());
        assert!(gw.post(&p, "bluesky", "come play", &t).is_err());
        let posted = mock.posted.lock().unwrap();
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0], ("oauth-secret".into(), "come play".into()));
    }

    #[test]
    fn no_token_no_post() {
        let (gw, mock, _) = setup();
        assert!(gw
            .post(&PlayerId::new("p1"), "bluesky", "hi", "forged")
            .is_err());
        assert!(mock.posted.lock().unwrap().is_empty());
    }

    #[test]
    fn unconnected_account_keeps_approval() {
        let (gw, mock, ap) = setup();
        let p = PlayerId::new("p1");
        let t = ap.issue(&p, "x", "hi").unwrap();
        assert!(matches!(
            gw.post(&p, "x", "hi", &t),
            Err(Error::NotFound(_))
        ));
        assert!(ap.consume(&t, &p, "x", "hi").is_ok());
        assert!(matches!(
            gw.post(&p, "myspace", "hi", &t),
            Err(Error::Invalid(_))
        ));
        assert!(mock.posted.lock().unwrap().is_empty());
    }
}
