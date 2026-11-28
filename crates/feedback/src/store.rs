//! In-memory feedback store. The Postgres store (P3) implements the same trait.

use crate::filter::{ControlCharFilter, TextFilter};
use mandate_types::services::FeedbackStore;
use mandate_types::{
    Error, FeedbackConsent, FeedbackContext, FeedbackId, FeedbackReceipt, FeedbackReport,
    FeedbackStatus, FeedbackUpdate, PlayerId, Result,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use mandate_types::feedback::{MAX_PER_DAY, MAX_PER_MATCH};

pub(crate) const DAY: u64 = 86_400;
pub(crate) const DEDUPE_WINDOW: u64 = 3_600;
pub(crate) const HOLD_TTL: u64 = DAY;
pub(crate) const MAX_HELD: usize = 3;

/// Source of the current time in seconds since the Unix epoch. Tests use a fixed clock.
pub trait Clock: Send + Sync {
    /// Seconds since the Unix epoch.
    fn now(&self) -> u64;
}

/// The real clock.
#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// A saved report with its triage state.
#[derive(Debug, Clone)]
pub struct StoredReport {
    /// Report id.
    pub id: FeedbackId,
    /// Account that sent it (internal id only, never an email).
    pub player: PlayerId,
    /// The report.
    pub report: FeedbackReport,
    /// Client and version info added by the gateway.
    pub ctx: FeedbackContext,
    /// Triage status.
    pub status: FeedbackStatus,
    /// Saved at, seconds since the Unix epoch.
    pub created: u64,
    /// How many later duplicates were merged into it.
    pub merged: u32,
}

struct Held {
    player: PlayerId,
    report: FeedbackReport,
    ctx: FeedbackContext,
    id: FeedbackId,
    until: u64,
}

#[derive(Default)]
struct Inner {
    consent: HashMap<PlayerId, FeedbackConsent>,
    reports: Vec<StoredReport>,
    updates: HashMap<PlayerId, Vec<FeedbackUpdate>>,
    /// Held reports by SHA-256 of their one-time token.
    held: HashMap<[u8; 32], Held>,
    next: u64,
}

/// Feedback store kept in memory.
pub struct MemoryStore {
    inner: Mutex<Inner>,
    clock: Arc<dyn Clock>,
    filter: Arc<dyn TextFilter>,
    consent_url: String,
}

impl MemoryStore {
    /// A store using the system clock and the control-character filter. `consent_url` is the
    /// base of the one-click consent page, such as `https://mandateofearth.com/consent/feedback`.
    pub fn new(consent_url: impl Into<String>) -> Self {
        Self::with(
            Arc::new(SystemClock),
            Arc::new(ControlCharFilter),
            consent_url,
        )
    }

    /// A store with a chosen clock and text filter.
    pub fn with(
        clock: Arc<dyn Clock>,
        filter: Arc<dyn TextFilter>,
        consent_url: impl Into<String>,
    ) -> Self {
        Self {
            inner: Mutex::default(),
            clock,
            filter,
            consent_url: consent_url.into(),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Inner>> {
        self.inner
            .lock()
            .map_err(|_| Error::Internal("feedback store poisoned".into()))
    }

    fn check(&self, report: &FeedbackReport) -> Result<()> {
        check_report(self.filter.as_ref(), report)
    }

    /// The one-click consent page: the player approved. Grants consent and saves their held
    /// reports. Returns the player so the page can say whose consent it recorded.
    pub fn approve_held(&self, token: &str) -> Result<PlayerId> {
        let now = self.clock.now();
        let mut g = self.lock()?;
        let held = g
            .held
            .remove(&hash(token))
            .ok_or_else(|| Error::NotFound("consent link".into()))?;
        if held.until < now {
            return Err(Error::NotFound("consent link".into()));
        }
        g.consent
            .insert(held.player.clone(), FeedbackConsent::Granted);
        let player = held.player.clone();
        let _ = save(
            &mut g,
            now,
            held.player,
            held.report,
            held.ctx,
            Some(held.id),
        );
        Ok(player)
    }
}

/// What the triage job needs from a store. The Postgres store implements it too.
pub trait TriageSource {
    /// Reports still in `Received`, oldest first.
    fn pending(&self) -> Result<Vec<StoredReport>>;
    /// Set a status; the reporting player gets a `feedback.updated` update.
    fn set_status(
        &self,
        id: &FeedbackId,
        status: FeedbackStatus,
        note: Option<String>,
    ) -> Result<()>;
}

impl TriageSource for MemoryStore {
    fn pending(&self) -> Result<Vec<StoredReport>> {
        let g = self.lock()?;
        Ok(g.reports
            .iter()
            .filter(|r| r.status == FeedbackStatus::Received)
            .cloned()
            .collect())
    }

    fn set_status(
        &self,
        id: &FeedbackId,
        status: FeedbackStatus,
        note: Option<String>,
    ) -> Result<()> {
        let mut g = self.lock()?;
        let r = g
            .reports
            .iter_mut()
            .find(|r| &r.id == id)
            .ok_or_else(|| Error::NotFound("report".into()))?;
        r.status = status;
        let player = r.player.clone();
        let list = g.updates.entry(player).or_default();
        let cursor = list.last().map_or(1, |u| u.cursor + 1);
        list.push(FeedbackUpdate {
            cursor,
            id: id.clone(),
            status,
            note,
        });
        Ok(())
    }
}

/// Validate caps and screen the text. Shared by every store.
pub(crate) fn check_report(filter: &dyn TextFilter, report: &FeedbackReport) -> Result<()> {
    report.validate()?;
    if !filter.allows(&report.summary)
        || !filter.allows(&report.details)
        || !report.moment.as_deref().is_none_or(|m| filter.allows(m))
    {
        return Err(Error::Invalid(
            "report text was refused by the filter".into(),
        ));
    }
    Ok(())
}

pub(crate) fn hash(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

pub(crate) fn fingerprint(r: &FeedbackReport) -> [u8; 32] {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let mut h = Sha256::new();
    h.update(format!(
        "{:?}|{}|{}",
        r.kind,
        norm(&r.summary),
        norm(&r.details)
    ));
    h.finalize().into()
}

/// Save a report, applying the duplicate window and the limits. The caller checked consent.
fn save(
    g: &mut Inner,
    now: u64,
    player: PlayerId,
    report: FeedbackReport,
    ctx: FeedbackContext,
    id: Option<FeedbackId>,
) -> Result<FeedbackReceipt> {
    let fp = fingerprint(&report);
    if let Some(dup) = g.reports.iter_mut().find(|r| {
        r.player == player
            && now.saturating_sub(r.created) < DEDUPE_WINDOW
            && fingerprint(&r.report) == fp
    }) {
        dup.merged += 1;
        return Ok(FeedbackReceipt {
            id: dup.id.clone(),
            merged: true,
        });
    }
    let mine = || g.reports.iter().filter(|r| r.player == player);
    if mine().filter(|r| r.created / DAY == now / DAY).count() >= MAX_PER_DAY as usize {
        return Err(Error::Limit(format!("at most {MAX_PER_DAY} reports a day")));
    }
    if report.match_id.is_some()
        && mine()
            .filter(|r| r.report.match_id == report.match_id)
            .count()
            >= MAX_PER_MATCH as usize
    {
        return Err(Error::Limit(format!(
            "at most {MAX_PER_MATCH} reports per match"
        )));
    }
    let id = id.unwrap_or_else(|| {
        g.next += 1;
        FeedbackId::new(format!("fb-{}", g.next))
    });
    g.reports.push(StoredReport {
        id: id.clone(),
        player,
        report,
        ctx,
        status: FeedbackStatus::Received,
        created: now,
        merged: 0,
    });
    Ok(FeedbackReceipt { id, merged: false })
}

impl FeedbackStore for MemoryStore {
    fn consent(&self, player: &PlayerId) -> Result<FeedbackConsent> {
        Ok(self
            .lock()?
            .consent
            .get(player)
            .copied()
            .unwrap_or(FeedbackConsent::Unknown))
    }

    fn set_consent(&self, player: &PlayerId, granted: bool) -> Result<()> {
        let now = self.clock.now();
        let mut g = self.lock()?;
        let state = if granted {
            FeedbackConsent::Granted
        } else {
            FeedbackConsent::Revoked
        };
        g.consent.insert(player.clone(), state);
        let mine: Vec<[u8; 32]> = g
            .held
            .iter()
            .filter(|(_, h)| &h.player == player)
            .map(|(k, _)| *k)
            .collect();
        for k in mine {
            if let Some(h) = g.held.remove(&k) {
                if granted && h.until >= now {
                    let _ = save(&mut g, now, h.player, h.report, h.ctx, Some(h.id));
                }
            }
        }
        Ok(())
    }

    fn submit(
        &self,
        player: &PlayerId,
        report: FeedbackReport,
        ctx: FeedbackContext,
    ) -> Result<FeedbackReceipt> {
        self.check(&report)?;
        let now = self.clock.now();
        let mut g = self.lock()?;
        if g.consent.get(player) != Some(&FeedbackConsent::Granted) {
            return Err(Error::Forbidden(
                "the player has not approved sending feedback".into(),
            ));
        }
        save(&mut g, now, player.clone(), report, ctx, None)
    }

    fn hold_for_consent(
        &self,
        player: &PlayerId,
        report: FeedbackReport,
        ctx: FeedbackContext,
    ) -> Result<(FeedbackId, String)> {
        self.check(&report)?;
        let now = self.clock.now();
        let mut g = self.lock()?;
        g.held.retain(|_, h| h.until >= now);
        if g.held.values().filter(|h| &h.player == player).count() >= MAX_HELD {
            return Err(Error::Limit("too many reports waiting for approval".into()));
        }
        let mut raw = [0u8; 24];
        getrandom::fill(&mut raw).map_err(|e| Error::Internal(e.to_string()))?;
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        g.next += 1;
        let id = FeedbackId::new(format!("fb-{}", g.next));
        g.held.insert(
            hash(&token),
            Held {
                player: player.clone(),
                report,
                ctx,
                id: id.clone(),
                until: now + HOLD_TTL,
            },
        );
        Ok((id, format!("{}?t={token}", self.consent_url)))
    }

    fn updates_since(&self, player: &PlayerId, cursor: u64) -> Result<Vec<FeedbackUpdate>> {
        let g = self.lock()?;
        Ok(g.updates.get(player).map_or_else(Vec::new, |l| {
            l.iter().filter(|u| u.cursor > cursor).cloned().collect()
        }))
    }

    fn forget_player(&self, player: &PlayerId) -> Result<u64> {
        let mut g = self.lock()?;
        let before = g.reports.len();
        g.reports.retain(|r| &r.player != player);
        g.updates.remove(player);
        g.consent.remove(player);
        g.held.retain(|_, h| &h.player != player);
        Ok((before - g.reports.len()) as u64)
    }
}

#[cfg(test)]
mod tests;
