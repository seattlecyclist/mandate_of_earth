//! Feedback store on Postgres. Same rules as [`crate::MemoryStore`]; a per-player advisory lock
//! makes limits and duplicate merging safe across processes. Reports are kept 12 months.

use crate::filter::{ControlCharFilter, TextFilter};
use crate::store::{
    check_report, fingerprint, hash, Clock, StoredReport, SystemClock, TriageSource, DAY,
    DEDUPE_WINDOW, HOLD_TTL, MAX_HELD,
};
use mandate_types::feedback::{MAX_PER_DAY, MAX_PER_MATCH};
use mandate_types::services::FeedbackStore;
use mandate_types::{
    Error, FeedbackConsent, FeedbackContext, FeedbackId, FeedbackReceipt, FeedbackReport,
    FeedbackStatus, FeedbackUpdate, PlayerId, Result,
};
use postgres::{Client, NoTls, Row, Transaction};
use std::sync::{Arc, Mutex};

/// Retention for reports: 12 months.
pub const RETENTION_SECS: u64 = 365 * DAY;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS feedback_reports (
    id text PRIMARY KEY, player text NOT NULL, report text NOT NULL, ctx text NOT NULL,
    fingerprint bytea NOT NULL, match_id text, status text NOT NULL DEFAULT 'received',
    created bigint NOT NULL, merged integer NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS feedback_reports_player ON feedback_reports (player, created);
CREATE TABLE IF NOT EXISTS feedback_consent (player text PRIMARY KEY, state text NOT NULL);
CREATE TABLE IF NOT EXISTS feedback_updates (
    player text NOT NULL, cursor bigint NOT NULL, id text NOT NULL, status text NOT NULL, note text,
    PRIMARY KEY (player, cursor));
CREATE TABLE IF NOT EXISTS feedback_held (
    token_hash bytea PRIMARY KEY, player text NOT NULL, id text NOT NULL,
    report text NOT NULL, ctx text NOT NULL, until bigint NOT NULL);
";

fn db(e: postgres::Error) -> Error {
    // SQLSTATE only: never query parameters, which hold report text.
    Error::Internal(format!(
        "feedback db: {}",
        e.code().map_or("connection", |c| c.code())
    ))
}
fn js(e: serde_json::Error) -> Error {
    Error::Internal(format!("feedback json: {e}"))
}
fn status_str(s: FeedbackStatus) -> &'static str {
    match s {
        FeedbackStatus::Received => "received",
        FeedbackStatus::Triaged => "triaged",
        FeedbackStatus::Answered => "answered",
        FeedbackStatus::Fixed => "fixed",
        FeedbackStatus::Declined => "declined",
    }
}
fn parse_status(s: &str) -> FeedbackStatus {
    match s {
        "triaged" => FeedbackStatus::Triaged,
        "answered" => FeedbackStatus::Answered,
        "fixed" => FeedbackStatus::Fixed,
        "declined" => FeedbackStatus::Declined,
        _ => FeedbackStatus::Received,
    }
}
fn new_id() -> Result<FeedbackId> {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).map_err(|e| Error::Internal(e.to_string()))?;
    Ok(FeedbackId::new(format!(
        "fb-{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    )))
}
fn lock(tx: &mut Transaction<'_>, player: &PlayerId) -> Result<()> {
    tx.execute("SELECT pg_advisory_xact_lock(hashtext($1))", &[&player.0])
        .map_err(db)?;
    Ok(())
}

/// Postgres-backed store. One connection behind a mutex.
pub struct PgStore {
    client: Mutex<Client>,
    clock: Arc<dyn Clock>,
    filter: Arc<dyn TextFilter>,
    consent_url: String,
}

impl PgStore {
    /// Connect and create the schema if needed. The hop is host-only, so no TLS.
    pub fn connect(url: &str, consent_url: impl Into<String>) -> Result<Self> {
        Self::with(
            url,
            Arc::new(SystemClock),
            Arc::new(ControlCharFilter),
            consent_url,
        )
    }

    /// Connect with a chosen clock and text filter.
    pub fn with(
        url: &str,
        clock: Arc<dyn Clock>,
        filter: Arc<dyn TextFilter>,
        consent_url: impl Into<String>,
    ) -> Result<Self> {
        let mut c = Client::connect(url, NoTls).map_err(db)?;
        c.batch_execute(SCHEMA).map_err(db)?;
        Ok(Self {
            client: Mutex::new(c),
            clock,
            filter,
            consent_url: consent_url.into(),
        })
    }

    fn client(&self) -> Result<std::sync::MutexGuard<'_, Client>> {
        self.client
            .lock()
            .map_err(|_| Error::Internal("feedback store poisoned".into()))
    }

    /// Delete reports older than the retention period; returns how many went.
    pub fn purge_expired(&self) -> Result<u64> {
        let cutoff = self.clock.now().saturating_sub(RETENTION_SECS) as i64;
        self.client()?
            .execute(
                "DELETE FROM feedback_reports WHERE created < $1",
                &[&cutoff],
            )
            .map_err(db)
    }

    /// The consent page: the player approved. Grants consent and saves their held report.
    pub fn approve_held(&self, token: &str) -> Result<PlayerId> {
        let now = self.clock.now();
        let mut c = self.client()?;
        let mut tx = c.transaction().map_err(db)?;
        let row = tx
            .query_opt("DELETE FROM feedback_held WHERE token_hash = $1 RETURNING player, id, report, ctx, until", &[&hash(token).to_vec()])
            .map_err(db)?
            .ok_or_else(|| Error::NotFound("consent link".into()))?;
        let player = PlayerId::new(row.get::<_, String>(0));
        if (row.get::<_, i64>(4) as u64) < now {
            return Err(Error::NotFound("consent link".into()));
        }
        lock(&mut tx, &player)?;
        grant(&mut tx, &player)?;
        let (id, r, x) = (
            row.get::<_, String>(1),
            row.get::<_, String>(2),
            row.get::<_, String>(3),
        );
        let _ = save(
            &mut tx,
            now,
            &player,
            serde_json::from_str(&r).map_err(js)?,
            serde_json::from_str(&x).map_err(js)?,
            Some(FeedbackId::new(id)),
        );
        tx.commit().map_err(db)?;
        Ok(player)
    }
}

fn grant(tx: &mut Transaction<'_>, p: &PlayerId) -> Result<()> {
    tx.execute("INSERT INTO feedback_consent VALUES ($1, 'granted') ON CONFLICT (player) DO UPDATE SET state = 'granted'", &[&p.0]).map_err(db)?;
    Ok(())
}

fn save(
    tx: &mut Transaction<'_>,
    now: u64,
    player: &PlayerId,
    report: FeedbackReport,
    ctx: FeedbackContext,
    id: Option<FeedbackId>,
) -> Result<FeedbackReceipt> {
    let fp = fingerprint(&report).to_vec();
    let floor = now.saturating_sub(DEDUPE_WINDOW) as i64;
    if let Some(r) = tx
        .query_opt("UPDATE feedback_reports SET merged = merged + 1 WHERE id = (SELECT id FROM feedback_reports WHERE player = $1 AND fingerprint = $2 AND created > $3 ORDER BY created LIMIT 1) RETURNING id", &[&player.0, &fp, &floor])
        .map_err(db)?
    {
        return Ok(FeedbackReceipt { id: FeedbackId::new(r.get::<_, String>(0)), merged: true });
    }
    let today: i64 = tx
        .query_one(
            "SELECT count(*) FROM feedback_reports WHERE player = $1 AND created / $3 = $2 / $3",
            &[&player.0, &(now as i64), &(DAY as i64)],
        )
        .map_err(db)?
        .get(0);
    if today >= i64::from(MAX_PER_DAY) {
        return Err(Error::Limit(format!("at most {MAX_PER_DAY} reports a day")));
    }
    let mid = report.match_id.as_ref().map(|m| m.0.clone());
    if let Some(m) = &mid {
        let n: i64 = tx
            .query_one(
                "SELECT count(*) FROM feedback_reports WHERE player = $1 AND match_id = $2",
                &[&player.0, m],
            )
            .map_err(db)?
            .get(0);
        if n >= i64::from(MAX_PER_MATCH) {
            return Err(Error::Limit(format!(
                "at most {MAX_PER_MATCH} reports per match"
            )));
        }
    }
    let id = match id {
        Some(i) => i,
        None => new_id()?,
    };
    tx.execute(
        "INSERT INTO feedback_reports (id, player, report, ctx, fingerprint, match_id, created) VALUES ($1,$2,$3,$4,$5,$6,$7)",
        &[&id.0, &player.0, &serde_json::to_string(&report).map_err(js)?, &serde_json::to_string(&ctx).map_err(js)?, &fp, &mid, &(now as i64)],
    )
    .map_err(db)?;
    Ok(FeedbackReceipt { id, merged: false })
}

impl FeedbackStore for PgStore {
    fn consent(&self, player: &PlayerId) -> Result<FeedbackConsent> {
        let r = self
            .client()?
            .query_opt(
                "SELECT state FROM feedback_consent WHERE player = $1",
                &[&player.0],
            )
            .map_err(db)?;
        Ok(match r.as_ref().map(|r| r.get::<_, String>(0)).as_deref() {
            Some("granted") => FeedbackConsent::Granted,
            Some(_) => FeedbackConsent::Revoked,
            None => FeedbackConsent::Unknown,
        })
    }

    fn set_consent(&self, player: &PlayerId, granted: bool) -> Result<()> {
        let now = self.clock.now();
        let mut c = self.client()?;
        let mut tx = c.transaction().map_err(db)?;
        lock(&mut tx, player)?;
        let state = if granted { "granted" } else { "revoked" };
        tx.execute("INSERT INTO feedback_consent VALUES ($1, $2) ON CONFLICT (player) DO UPDATE SET state = $2", &[&player.0, &state]).map_err(db)?;
        let held = tx
            .query(
                "DELETE FROM feedback_held WHERE player = $1 RETURNING id, report, ctx, until",
                &[&player.0],
            )
            .map_err(db)?;
        for h in held
            .iter()
            .filter(|_| granted)
            .filter(|h| h.get::<_, i64>(3) as u64 >= now)
        {
            let (r, x) = (h.get::<_, String>(1), h.get::<_, String>(2));
            let _ = save(
                &mut tx,
                now,
                player,
                serde_json::from_str(&r).map_err(js)?,
                serde_json::from_str(&x).map_err(js)?,
                Some(FeedbackId::new(h.get::<_, String>(0))),
            );
        }
        tx.commit().map_err(db)
    }

    fn submit(
        &self,
        player: &PlayerId,
        report: FeedbackReport,
        ctx: FeedbackContext,
    ) -> Result<FeedbackReceipt> {
        check_report(self.filter.as_ref(), &report)?;
        let now = self.clock.now();
        let mut c = self.client()?;
        let mut tx = c.transaction().map_err(db)?;
        lock(&mut tx, player)?;
        let ok = tx
            .query_opt(
                "SELECT 1 FROM feedback_consent WHERE player = $1 AND state = 'granted'",
                &[&player.0],
            )
            .map_err(db)?;
        if ok.is_none() {
            return Err(Error::Forbidden(
                "the player has not approved sending feedback".into(),
            ));
        }
        let r = save(&mut tx, now, player, report, ctx, None)?;
        tx.commit().map_err(db)?;
        Ok(r)
    }

    fn hold_for_consent(
        &self,
        player: &PlayerId,
        report: FeedbackReport,
        ctx: FeedbackContext,
    ) -> Result<(FeedbackId, String)> {
        check_report(self.filter.as_ref(), &report)?;
        let now = self.clock.now() as i64;
        let mut c = self.client()?;
        let mut tx = c.transaction().map_err(db)?;
        lock(&mut tx, player)?;
        tx.execute("DELETE FROM feedback_held WHERE until < $1", &[&now])
            .map_err(db)?;
        let n: i64 = tx
            .query_one(
                "SELECT count(*) FROM feedback_held WHERE player = $1",
                &[&player.0],
            )
            .map_err(db)?
            .get(0);
        if n >= MAX_HELD as i64 {
            return Err(Error::Limit("too many reports waiting for approval".into()));
        }
        let mut raw = [0u8; 24];
        getrandom::fill(&mut raw).map_err(|e| Error::Internal(e.to_string()))?;
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let id = new_id()?;
        tx.execute(
            "INSERT INTO feedback_held VALUES ($1,$2,$3,$4,$5,$6)",
            &[
                &hash(&token).to_vec(),
                &player.0,
                &id.0,
                &serde_json::to_string(&report).map_err(js)?,
                &serde_json::to_string(&ctx).map_err(js)?,
                &(now + HOLD_TTL as i64),
            ],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok((id, format!("{}?t={token}", self.consent_url)))
    }

    fn updates_since(&self, player: &PlayerId, cursor: u64) -> Result<Vec<FeedbackUpdate>> {
        let rows = self.client()?.query("SELECT cursor, id, status, note FROM feedback_updates WHERE player = $1 AND cursor > $2 ORDER BY cursor", &[&player.0, &(cursor as i64)]).map_err(db)?;
        Ok(rows
            .iter()
            .map(|r| FeedbackUpdate {
                cursor: r.get::<_, i64>(0) as u64,
                id: FeedbackId::new(r.get::<_, String>(1)),
                status: parse_status(&r.get::<_, String>(2)),
                note: r.get(3),
            })
            .collect())
    }

    fn forget_player(&self, player: &PlayerId) -> Result<u64> {
        let mut c = self.client()?;
        let mut tx = c.transaction().map_err(db)?;
        lock(&mut tx, player)?;
        let n = tx
            .execute(
                "DELETE FROM feedback_reports WHERE player = $1",
                &[&player.0],
            )
            .map_err(db)?;
        for t in ["feedback_updates", "feedback_consent", "feedback_held"] {
            tx.execute(&format!("DELETE FROM {t} WHERE player = $1"), &[&player.0])
                .map_err(db)?;
        }
        tx.commit().map_err(db)?;
        Ok(n)
    }
}

fn stored(r: &Row) -> Result<StoredReport> {
    Ok(StoredReport {
        id: FeedbackId::new(r.get::<_, String>(0)),
        player: PlayerId::new(r.get::<_, String>(1)),
        report: serde_json::from_str(&r.get::<_, String>(2)).map_err(js)?,
        ctx: serde_json::from_str(&r.get::<_, String>(3)).map_err(js)?,
        status: parse_status(&r.get::<_, String>(4)),
        created: r.get::<_, i64>(5) as u64,
        merged: r.get::<_, i32>(6) as u32,
    })
}

impl TriageSource for PgStore {
    fn pending(&self) -> Result<Vec<StoredReport>> {
        let rows = self.client()?.query("SELECT id, player, report, ctx, status, created, merged FROM feedback_reports WHERE status = 'received' ORDER BY created, id", &[]).map_err(db)?;
        rows.iter().map(stored).collect()
    }

    fn set_status(
        &self,
        id: &FeedbackId,
        status: FeedbackStatus,
        note: Option<String>,
    ) -> Result<()> {
        let mut c = self.client()?;
        let mut tx = c.transaction().map_err(db)?;
        let r = tx
            .query_opt(
                "UPDATE feedback_reports SET status = $2 WHERE id = $1 RETURNING player",
                &[&id.0, &status_str(status)],
            )
            .map_err(db)?
            .ok_or_else(|| Error::NotFound("report".into()))?;
        let player = PlayerId::new(r.get::<_, String>(0));
        lock(&mut tx, &player)?;
        tx.execute("INSERT INTO feedback_updates SELECT $1, coalesce(max(cursor), 0) + 1, $2, $3, $4 FROM feedback_updates WHERE player = $1", &[&player.0, &id.0, &status_str(status), &note]).map_err(db)?;
        tx.commit().map_err(db)
    }
}

#[cfg(test)]
mod tests;
