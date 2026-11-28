//! The service the MCP and API gateways call: `draft_share`, `approve_share`,
//! `reject_share` and `post_share`. It ties the ask limits, draft rules, approval
//! tokens and posting together. There is deliberately no method that posts
//! without a token from `approve_share`.

use crate::approval::Approvals;
use crate::clock::Clock;
use crate::draft::{compose, validate, ContentFilter};
use crate::invite::Invites;
use crate::platform::Gateway;
use crate::policy::AskLedger;
use crate::share::{share_target, ShareTarget};
use mandate_types::services::SocialPoster;
use mandate_types::{Error, PlayerId, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A draft shown to the owner for Approve, Edit or Reject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// Proposed post text.
    pub text: String,
    /// The invite link inside it.
    pub invite_link: String,
}

/// The result of the owner approving a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approved {
    /// Single-use token for `post_share`; only useful with a connected account.
    pub token: String,
    /// What to open or copy when no account is connected.
    pub share: ShareTarget,
}

/// Draft, approve and post.
pub struct SocialService {
    gateway: Gateway,
    approvals: Arc<Approvals>,
    invites: Invites,
    filter: Arc<dyn ContentFilter>,
    clock: Arc<dyn Clock>,
    ledgers: Mutex<HashMap<PlayerId, AskLedger>>,
}

impl SocialService {
    /// Wire the parts together; `approvals` must be the one the gateway uses.
    pub fn new(
        gateway: Gateway,
        approvals: Arc<Approvals>,
        invites: Invites,
        filter: Arc<dyn ContentFilter>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            gateway,
            approvals,
            invites,
            filter,
            clock,
            ledgers: Mutex::new(HashMap::new()),
        }
    }

    fn ledger<R>(&self, p: &PlayerId, f: impl FnOnce(&mut AskLedger) -> R) -> Result<R> {
        let mut m = self
            .ledgers
            .lock()
            .map_err(|_| Error::Internal("ledger poisoned".into()))?;
        Ok(f(m.entry(p.clone()).or_default()))
    }

    /// An agent asks to post. Fails if the limits say not now; otherwise returns a draft.
    pub fn draft_share(
        &self,
        player: &PlayerId,
        match_id: &str,
        room: &str,
        platform: &str,
        intro: &str,
        agent_line: &str,
    ) -> Result<Draft> {
        let now = self.clock.now();
        self.ledger(player, |l| {
            l.check(now, match_id, platform)
                .map_err(|r| Error::Limit(format!("not asking now: {r:?}")))
        })??;
        let invite_link = self.invites.link(room, player)?;
        let text = compose(intro, agent_line, &invite_link);
        validate(platform, &text, &invite_link, self.filter.as_ref())?;
        self.ledger(player, |l| l.record_ask(now, match_id))?;
        Ok(Draft { text, invite_link })
    }

    /// The owner approved `final_text` (possibly edited). Only the owner's UI path calls this.
    pub fn approve_share(
        &self,
        player: &PlayerId,
        platform: &str,
        final_text: &str,
        invite_link: &str,
    ) -> Result<Approved> {
        validate(platform, final_text, invite_link, self.filter.as_ref())?;
        let share = share_target(platform, final_text, invite_link)
            .ok_or_else(|| Error::Invalid(format!("unsupported platform {platform}")))?;
        let token = self.approvals.issue(player, platform, final_text)?;
        let now = self.clock.now();
        self.ledger(player, |l| l.record_answer(now, true))?;
        Ok(Approved { token, share })
    }

    /// The owner rejected the ask.
    pub fn reject_share(&self, player: &PlayerId) -> Result<()> {
        let now = self.clock.now();
        self.ledger(player, |l| l.record_answer(now, false))
    }

    /// Post for a connected account. Needs the token from `approve_share`.
    pub fn post_share(
        &self,
        player: &PlayerId,
        platform: &str,
        text: &str,
        token: &str,
    ) -> Result<String> {
        self.gateway.post(player, platform, text, token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::MemoryGrants;
    use crate::clock::ManualClock;
    use crate::draft::AllowAll;
    use crate::platform::MockPlatform;
    use mandate_types::mocks::MockVault;
    use mandate_types::services::PiiVault;

    struct Connected;
    impl PiiVault for Connected {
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
        fn social_token(&self, _: &PlayerId, _: &str) -> Result<Option<String>> {
            Ok(Some("oauth".into()))
        }
        fn forget_player(&self, _: &PlayerId) -> Result<u64> {
            Ok(0)
        }
    }

    fn svc() -> (SocialService, Arc<MockPlatform>) {
        let clock = Arc::new(ManualClock::new(1_000));
        let approvals = Arc::new(Approvals::new(
            Arc::new(MemoryGrants::default()),
            clock.clone(),
        ));
        let mock = Arc::new(MockPlatform::default());
        let gw = Gateway::new(approvals.clone(), Arc::new(Connected))
            .with_platform("bluesky", mock.clone());
        let invites = Invites::new(&[9u8; 32], "https://moe.invalid", clock.clone()).unwrap();
        (
            SocialService::new(gw, approvals, invites, Arc::new(AllowAll), clock),
            mock,
        )
    }

    #[test]
    fn full_flow_posts_exactly_the_approved_text() {
        let (s, mock) = svc();
        let p = PlayerId::new("p");
        let d = s
            .draft_share(
                &p,
                "m1",
                "r1",
                "bluesky",
                "Playing Mandate of Earth.",
                "Come join.",
            )
            .unwrap();
        let a = s
            .approve_share(&p, "bluesky", &d.text, &d.invite_link)
            .unwrap();
        assert!(matches!(a.share, ShareTarget::Open(_)));
        let edited = format!("{} !", d.text);
        assert!(s.post_share(&p, "bluesky", &edited, &a.token).is_err());
        let a = s
            .approve_share(&p, "bluesky", &d.text, &d.invite_link)
            .unwrap();
        assert!(s.post_share(&p, "bluesky", &d.text, &a.token).is_ok());
        assert_eq!(mock.posted.lock().unwrap().len(), 1);
    }

    #[test]
    fn draft_alone_posts_nothing_and_limits_apply() {
        let (s, mock) = svc();
        let p = PlayerId::new("p");
        s.draft_share(&p, "m1", "r1", "bluesky", "Hi.", "").unwrap();
        assert!(s.draft_share(&p, "m1", "r1", "bluesky", "Hi.", "").is_err());
        assert!(mock.posted.lock().unwrap().is_empty());
    }

    #[test]
    fn approve_rejects_smuggled_links_and_two_rejections_pause() {
        let (s, _) = svc();
        let p = PlayerId::new("p");
        let d = s.draft_share(&p, "m1", "r1", "bluesky", "Hi.", "").unwrap();
        let bad = format!("{} http://evil.invalid", d.text);
        assert!(s
            .approve_share(&p, "bluesky", &bad, &d.invite_link)
            .is_err());
        s.reject_share(&p).unwrap();
        s.reject_share(&p).unwrap();
        assert!(s.draft_share(&p, "m2", "r1", "bluesky", "Hi.", "").is_err());
    }
}
