//! Deterministic mocks of every service trait.

use crate::services::{FeedbackStore, HouseModel, MatchService, PiiVault, SocialPoster};
use crate::{
    Command, Draft, Error, Event, FeedbackConsent, FeedbackContext, FeedbackId, FeedbackReceipt,
    FeedbackReport, FeedbackUpdate, JoinRequest, MatchId, MatchState, Moment, MomentKind,
    MomentView, PlayerId, Result, RoomInfo, Season, SeatId, Ticket, MAX_OPTIONS, MAX_ORDER,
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
            seasons: 0,
            ended: false,
            winner: None,
            path: None,
            blocs: vec![],
        })
    }
    fn answer(&self, id: &MatchId, seat: &SeatId, moment: &Moment, _: &str) -> Result<()> {
        match self.moment(id, seat)? {
            Some(v) if v.moment.kind == moment.kind => Ok(()),
            _ => Err(Error::Invalid("no such moment open".into())),
        }
    }
    fn events_since(&self, id: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![Event::SeasonStarted(id.clone(), Season(1))])
    }
    fn rooms(&self) -> Result<Vec<RoomInfo>> {
        Ok(vec![RoomInfo {
            match_id: MatchId::new("us-1"),
            country: "us".into(),
            starts_at: 1_800_000_000,
            seats: 4,
            players: 0,
        }])
    }
    fn join(&self, _: &PlayerId, req: &JoinRequest) -> Result<Ticket> {
        if req.country != "us" {
            return Err(Error::NotFound(req.country.clone()));
        }
        Ok(Ticket {
            match_id: MatchId::new("us-1"),
            seat: SeatId::new("red"),
            starts_at: 1_800_000_000,
        })
    }
    fn seat_of(&self, _: &MatchId, _: &PlayerId) -> Result<Option<SeatId>> {
        Ok(Some(SeatId::new("red")))
    }
    /// Seat `red` always has a propose moment open.
    fn moment(&self, id: &MatchId, seat: &SeatId) -> Result<Option<MomentView>> {
        Ok((seat.0 == "red").then(|| {
            MomentView::new(
                Moment {
                    match_id: id.clone(),
                    seat: seat.clone(),
                    season: Season(10),
                    kind: MomentKind::Propose,
                    deadline_secs: 30,
                },
                r#"{"context":{},"digest":{}}"#.into(),
            )
        }))
    }
    fn draft(&self, _: &MatchId, seat: &SeatId, _: &Moment, d: &Draft) -> Result<()> {
        if seat.0 != "red" {
            return Err(Error::NotFound("moment".into()));
        }
        if d.options.is_empty() || d.options.len() > MAX_OPTIONS {
            return Err(Error::Invalid("a draft has 1 to 3 options".into()));
        }
        Ok(())
    }
    fn command(&self, _: &MatchId, seat: &SeatId, c: &Command) -> Result<()> {
        if seat.0 != "red" {
            return Err(Error::NotFound("moment".into()));
        }
        match c {
            Command::Pick(i) if (*i as usize) < MAX_OPTIONS => Ok(()),
            Command::Pick(_) => Err(Error::Invalid("no_such_option".into())),
            Command::Order(o) if o.chars().count() > MAX_ORDER => {
                Err(Error::Invalid("order over 140 characters".into()))
            }
            Command::Order(_) => Ok(()),
        }
    }
    fn directive(&self, _: &MatchId, _: &SeatId, text: &str) -> Result<()> {
        if text.chars().count() > 140 {
            return Err(Error::Invalid("directive over 140 characters".into()));
        }
        Ok(())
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
    fn mock_match_answers_only_open_moment() {
        let (m, id, red) = (MockMatch, MatchId::new("us-1"), SeatId::new("red"));
        let open = m.moment(&id, &red).unwrap().unwrap().moment;
        assert!(m.answer(&id, &red, &open, "{}").is_ok());
        let respond = Moment {
            kind: MomentKind::Respond,
            ..open.clone()
        };
        assert!(m.answer(&id, &red, &respond, "{}").is_err());
        assert!(m.moment(&id, &SeatId::new("blue")).unwrap().is_none());
        assert_eq!(m.rooms().unwrap()[0].seats, 4);
        assert!(m.replay(&id).is_err());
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

/// In-memory world store for tests and single-process runs.
#[derive(Debug, Default)]
pub struct MemoryWorld(std::sync::Mutex<WorldRows>);

/// [`MemoryWorld`] contents.
#[derive(Debug, Default)]
pub struct WorldRows {
    /// `(era, country, match, civ, permille)`.
    pub influence: Vec<(String, String, String, String, u32)>,
    /// Civilization name to `(player, look)`.
    pub civs: std::collections::BTreeMap<String, (PlayerId, crate::CivLook)>,
    /// Player id to the unix second of their last name change.
    pub renamed: std::collections::BTreeMap<String, u64>,
}

impl MemoryWorld {
    fn rows(&self) -> std::sync::MutexGuard<'_, WorldRows> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl crate::services::WorldStore for MemoryWorld {
    fn record_match(&self, m: &crate::MatchInfluence) -> Result<()> {
        let mut r = self.rows();
        if r.influence.iter().any(|x| x.2 == m.match_id.0) {
            return Ok(());
        }
        for s in &m.influence {
            let row = (
                m.era.clone(),
                m.country.clone(),
                m.match_id.0.clone(),
                s.civ.clone(),
                s.share_permille,
            );
            r.influence.push(row);
        }
        Ok(())
    }
    fn tallies(&self, era: &str) -> Result<Vec<crate::CountryTally>> {
        let r = self.rows();
        Ok(crate::tally(
            r.influence
                .iter()
                .filter(|x| x.0 == era)
                .map(|x| (x.1.as_str(), x.2.as_str(), x.3.as_str(), x.4)),
        ))
    }
    fn save_civ(&self, player: &PlayerId, name: &str, look: &crate::CivLook) -> Result<()> {
        use crate::name::{check_name, name_key, rename_at};
        let name = check_name(name)?;
        let key = name_key(&name);
        let mut r = self.rows();
        if r.civs
            .iter()
            .any(|(n, (p, _))| p != player && name_key(n) == key)
        {
            return Err(Error::Invalid("that name is taken by another agent".into()));
        }
        let current = r
            .civs
            .iter()
            .find(|(_, (p, _))| p == player)
            .map(|(n, _)| name_key(n));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let last = r.renamed.get(&player.0).copied();
        if let Some(t) = rename_at(current.as_deref(), last, &key, now)? {
            r.renamed.insert(player.0.clone(), t);
        }
        r.civs.retain(|_, (p, _)| p != player);
        r.civs.insert(name, (player.clone(), look.clone()));
        Ok(())
    }
    fn civ_of(&self, player: &PlayerId) -> Result<Option<String>> {
        Ok(self
            .rows()
            .civs
            .iter()
            .find(|(_, (p, _))| p == player)
            .map(|(n, _)| n.clone()))
    }
    fn owner_of(&self, name: &str) -> Result<Option<PlayerId>> {
        let key = crate::name::name_key(name);
        Ok(self
            .rows()
            .civs
            .iter()
            .find(|(n, _)| crate::name::name_key(n) == key)
            .map(|(_, (p, _))| p.clone()))
    }
    fn looks(
        &self,
        names: &[String],
    ) -> Result<std::collections::BTreeMap<String, crate::CivLook>> {
        use crate::name::name_key;
        let r = self.rows();
        Ok(names
            .iter()
            .filter_map(|n| {
                let key = name_key(n);
                r.civs
                    .iter()
                    .find(|(stored, _)| name_key(stored) == key)
                    .map(|(_, (_, l))| (n.clone(), l.clone()))
            })
            .collect())
    }
}
