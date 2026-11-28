//! Deterministic mocks of every service trait.

use crate::services::{HouseModel, MatchService, PiiVault, SocialPoster};
use crate::{Error, Event, MatchId, MatchState, Moment, PlayerId, Result, Season, SeatId};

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
}
