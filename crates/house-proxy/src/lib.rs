//! House proxy: the only place that talks to a model API for house-funded seats.
//!
//! * The production key lives in [`ApiKey`], loaded from the environment at run time and never
//!   printed, logged or serialized.
//! * Every call is reserved against the ledger ([`ledger::Ledger`]) before it is made and settled
//!   with the real usage afterwards, so concurrent calls cannot overshoot a budget.
//! * When a limit is hit, or the kill switch is on, callers get a scripted persona answer instead
//!   ([`Outcome::Scripted`]), so a match never stalls.
//!
//! Tests use [`backend::MockBackend`]; no real key belongs in the repo or CI.

pub mod anthropic;
pub mod backend;
pub mod config;
pub mod https;
pub mod ledger;
pub mod operator;
pub mod prod;
pub mod scripted;

use std::sync::Arc;

use mandate_types::services::HouseModel;
use mandate_types::{MatchId, PlayerId, SeatId};

pub use backend::{ApiKey, Backend, MockBackend, Usage};
pub use config::{Bucket, Config, Model, Prices};
pub use ledger::{Clock, Denied, Ledger, Snapshot, SystemClock};
pub use scripted::{DefaultScripted, Scripted};

/// One model call for a house seat.
#[derive(Debug, Clone)]
pub struct Request {
    /// Match the spend is metered to.
    pub match_id: MatchId,
    /// Seat the answer is for.
    pub seat: SeatId,
    /// Which budget bucket pays.
    pub bucket: Bucket,
    /// Persona name, used for the scripted fallback.
    pub persona: String,
    /// Full prompt, built by the agents crate (untrusted text already fenced).
    pub prompt: String,
    /// Output cap in tokens; clamped to the configured maximum.
    pub max_output_tokens: u32,
    /// Account the call is on behalf of; used for the per-account starter limit.
    pub account: Option<PlayerId>,
}

/// Result of a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A real model answered.
    Model {
        /// Answer text.
        text: String,
        /// Cost in micro-dollars.
        cost_micros: u64,
    },
    /// The model was not used; a scripted persona answered at no cost.
    Scripted {
        /// Answer text.
        text: String,
        /// Why the fallback was used.
        reason: Denied,
    },
}

impl Outcome {
    /// The answer text either way.
    pub fn text(&self) -> &str {
        match self {
            Outcome::Model { text, .. } | Outcome::Scripted { text, .. } => text,
        }
    }
}

/// Empty replies a seat may get in one match before its calls go straight to the scripted persona.
pub const MAX_EMPTY_PER_SEAT: u32 = 3;

/// The proxy. Cheap to clone; clones share one ledger.
#[derive(Clone)]
pub struct HouseProxy {
    ledger: Arc<Ledger>,
    backend: Arc<dyn Backend>,
    scripted: Arc<dyn Scripted>,
    cfg: Arc<Config>,
    persist: Option<Arc<std::path::PathBuf>>,
    /// Empty replies so far per (match, seat); a seat past [`MAX_EMPTY_PER_SEAT`] stops paying.
    empties: Arc<std::sync::Mutex<std::collections::HashMap<(MatchId, SeatId), u32>>>,
}

impl std::fmt::Debug for HouseProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HouseProxy")
            .field("fund_remaining_micros", &self.ledger.fund_remaining())
            .finish()
    }
}

impl HouseProxy {
    /// Build a proxy with the system clock and the default scripted persona.
    pub fn new(cfg: Config, backend: Arc<dyn Backend>) -> Self {
        Self::with_parts(
            cfg,
            backend,
            Arc::new(DefaultScripted),
            Arc::new(SystemClock),
        )
    }

    /// Build a proxy with explicit scripted fallback and clock (tests, agents crate).
    pub fn with_parts(
        cfg: Config,
        backend: Arc<dyn Backend>,
        scripted: Arc<dyn Scripted>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let cfg = Arc::new(cfg);
        Self {
            ledger: Arc::new(Ledger::new(cfg.clone(), clock)),
            backend,
            scripted,
            cfg,
            persist: None,
            empties: Arc::default(),
        }
    }

    /// Restore a proxy whose ledger continues from a saved snapshot.
    pub fn restore(self, snap: Snapshot) -> Self {
        self.ledger.restore(snap);
        self
    }

    /// Save the ledger snapshot to `path` after every billed call, so a restart keeps spend.
    pub fn persist_to(mut self, path: std::path::PathBuf) -> Self {
        self.persist = Some(Arc::new(path));
        self
    }

    /// The ledger, for metering reads, snapshots and the kill switch.
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// Make a call. Never fails: on any limit the scripted persona answers.
    pub fn call(&self, req: &Request) -> Outcome {
        let max_out = req.max_output_tokens.clamp(1, self.cfg.max_output_tokens);
        let model = self.cfg.model_for(req.bucket);
        let key = (req.match_id.clone(), req.seat.clone());
        if self
            .empties
            .lock()
            .map_or(0, |m| m.get(&key).copied().unwrap_or(0))
            >= MAX_EMPTY_PER_SEAT
        {
            return self.fallback(req, Denied::EmptyReply);
        }
        let reservation = match self.ledger.reserve(req, model, max_out) {
            Ok(r) => r,
            Err(reason) => return self.fallback(req, reason),
        };
        match self.backend.call(model, &req.prompt, max_out) {
            Ok(resp) => {
                let cost = self.ledger.settle(reservation, req, model, &resp.usage);
                if let Some(path) = &self.persist {
                    // A failed save must not lose the answer; the next call tries again.
                    let _ = prod::save_snapshot(&self.ledger.snapshot(), path);
                }
                if resp.text.trim().is_empty() {
                    // Billed but useless: the cost stays on the ledger, the seat falls back.
                    if let Ok(mut m) = self.empties.lock() {
                        *m.entry(key).or_default() += 1;
                    }
                    return self.fallback(req, Denied::EmptyReply);
                }
                Outcome::Model {
                    text: resp.text,
                    cost_micros: cost,
                }
            }
            Err(_) => {
                self.ledger.release(reservation, req);
                self.fallback(req, Denied::BackendError)
            }
        }
    }

    fn fallback(&self, req: &Request, reason: Denied) -> Outcome {
        self.ledger.note_fallback(&req.match_id, reason);
        Outcome::Scripted {
            text: self.scripted.answer(&req.persona, &req.prompt),
            reason,
        }
    }

    /// Adapter implementing the shared [`HouseModel`] trait for one match seat and bucket.
    pub fn for_seat(
        &self,
        match_id: MatchId,
        seat: SeatId,
        bucket: Bucket,
        persona: &str,
    ) -> SeatModel {
        SeatModel {
            proxy: self.clone(),
            match_id,
            seat,
            bucket,
            persona: persona.to_owned(),
        }
    }
}

/// [`HouseModel`] for one seat. A refused call returns `Err(Error::Limit)`.
#[derive(Debug, Clone)]
pub struct SeatModel {
    proxy: HouseProxy,
    match_id: MatchId,
    seat: SeatId,
    bucket: Bucket,
    persona: String,
}

impl HouseModel for SeatModel {
    fn complete(&self, prompt: &str) -> mandate_types::Result<(String, u64)> {
        let out = self.proxy.call(&Request {
            match_id: self.match_id.clone(),
            seat: self.seat.clone(),
            bucket: self.bucket,
            persona: self.persona.clone(),
            prompt: prompt.to_owned(),
            max_output_tokens: self.proxy.cfg.max_output_tokens,
            account: None,
        });
        match out {
            Outcome::Model { text, cost_micros } => Ok((text, cost_micros)),
            // The agents harness then plays the seat's full scripted persona with real match context.
            Outcome::Scripted { reason, .. } => {
                Err(mandate_types::Error::Limit(reason.to_string()))
            }
        }
    }
}
