//! Deterministic mocks of every service trait.

use crate::services::{FeedbackStore, HouseModel, MatchService, PiiVault, SocialPoster};
use crate::{
    Error, Event, FeedbackConsent, FeedbackContext, FeedbackId, FeedbackReceipt, FeedbackReport,
    FeedbackUpdate, MatchId, MatchState, Moment, PlayerId, Result, Season, SeatId,
};

/// Mock match service returning a fixed one-seat state.
#[derive(Debug, Default)]
pub struct MockMatch;

impl MatchService for MockMatch {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        Ok(MatchState {
            id: id.clone(),
            season: Season(1),
            seats: vec![],
            owners: vec![],
        })
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, id: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![Event::SeasonStarted(id.clone(), Season(1))])
    }
}

/// Mock house model: echoes the prompt length, costs nothing.
#[derive(Debug, Default)]
pub struct MockHouse;

impl HouseModel for MockHouse {
    fn complete(&self, prompt: &str) -> Result<(String, u64)> {
        Ok((format!("mock:{}", prompt.len()), 0))
    }
}

/// Mock vault holding nothing; never stores real data.
#[derive(Debug, Default)]
pub struct MockVault;

impl PiiVault for MockVault {
    fn store_email(&self, _: &PlayerId, email: &str) -> Result<String> {
        Ok(format!("blind:{}", email.len()))
    }
    fn find_by_email(&self, _: &str) -> Result<Option<PlayerId>> {
        Ok(None)
    }
    fn email_of(&self, _: &PlayerId) -> Result<Option<String>> {
        Ok(None)
    }
    fn store_social_token(&self, _: &PlayerId, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    fn social_token(&self, _: &PlayerId, _: &str) -> Result<Option<String>> {
        Ok(None)
    }
    fn forget_player(&self, _: &PlayerId) -> Result<u64> {
        Ok(0)
    }
}

/// Mock poster that only accepts the token `"ok"`.
#[derive(Debug, Default)]
pub struct MockSocial;

impl SocialPoster for MockSocial {
    fn post(&self, _: &PlayerId, _: &str, _: &str, token: &str) -> Result<String> {
        if token == "ok" {
            Ok("https://example.invalid/post/1".into())
        } else {
            Err(Error::Forbidden("missing approval token".into()))
        }
    }
}

/// Mock feedback store: keeps consent in memory, saves nothing else.
#[derive(Debug, Default)]
pub struct MockFeedback(std::sync::Mutex<std::collections::HashSet<PlayerId>>);

impl FeedbackStore for MockFeedback {
    fn consent(&self, player: &PlayerId) -> Result<FeedbackConsent> {
        let set = self
            .0
            .lock()
            .map_err(|_| Error::Internal("poisoned".into()))?;
        Ok(if set.contains(player) {
            FeedbackConsent::Granted
        } else {
            FeedbackConsent::Unknown
        })
    }
    fn set_consent(&self, player: &PlayerId, granted: bool) -> Result<()> {
        let mut set = self
            .0
            .lock()
            .map_err(|_| Error::Internal("poisoned".into()))?;
        if granted {
            set.insert(player.clone());
        } else {
            set.remove(player);
        }
        Ok(())
    }
    fn submit(
        &self,
        player: &PlayerId,
        report: FeedbackReport,
        _: FeedbackContext,
    ) -> Result<FeedbackReceipt> {
        report.validate()?;
        if self.consent(player)? != FeedbackConsent::Granted {
            return Err(Error::Forbidden(
                "feedback not approved by the player".into(),
            ));
        }
        Ok(FeedbackReceipt {
            id: FeedbackId::new("fb-mock"),
            merged: false,
        })
    }
    fn hold_for_consent(
        &self,
        _: &PlayerId,
        report: FeedbackReport,
        _: FeedbackContext,
    ) -> Result<(FeedbackId, String)> {
        report.validate()?;
        Ok((
            FeedbackId::new("fb-mock"),
            "https://mandateofearth.com/consent/feedback".into(),
        ))
    }
    fn updates_since(&self, _: &PlayerId, _: u64) -> Result<Vec<FeedbackUpdate>> {
        Ok(vec![])
    }
    fn forget_player(&self, player: &PlayerId) -> Result<u64> {
        self.set_consent(player, false)?;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn social_requires_token() {
        let p = PlayerId::new("p");
        assert!(MockSocial.post(&p, "x", "hi", "bad").is_err());
        assert!(MockSocial.post(&p, "x", "hi", "ok").is_ok());
    }

    #[test]
    fn state_roundtrips_json() {
        let s = MockMatch.state(&MatchId::new("m")).unwrap();
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<MatchState>(&j).unwrap(), s);
    }

    #[test]
    fn feedback_needs_consent_once() {
        let (m, p) = (MockFeedback::default(), PlayerId::new("p"));
        let r = FeedbackReport {
            kind: crate::FeedbackKind::Bug,
            summary: "s".into(),
            details: "d".into(),
            match_id: None,
            season: None,
            moment: None,
        };
        let c = FeedbackContext {
            client_name: "c".into(),
            client_version: "1".into(),
            engine_version: "e".into(),
            rules_version: "r".into(),
            match_log: None,
        };
        assert!(matches!(
            m.submit(&p, r.clone(), c.clone()),
            Err(Error::Forbidden(_))
        ));
        m.set_consent(&p, true).unwrap();
        assert!(m.submit(&p, r, c).is_ok());
    }
}
