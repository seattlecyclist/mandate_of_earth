//! `report_feedback` and its first-time consent.
//!
//! The first report from a player is not saved until the player approves it
//! in a form the client shows them and the model cannot answer:
//! 1. protocol 2026-07-28 clients with form elicitation get an
//!    `input_required` result; the retry carries the answer and a sealed
//!    `requestState` bound to the player and the exact report;
//! 2. older clients with form elicitation get an `elicitation/create` request;
//! 3. clients without elicitation get the report held and a one-click
//!    consent link on mandateofearth.com.
//!
//! Approving records consent, so later reports go straight through. Rejecting
//! discards the report, and the agent is told not to try again this session.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mandate_types::{FeedbackKind, FeedbackReport, MatchId, PlayerId, Season};
use rmcp::model::{
    ElicitRequest, ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationSchema,
    InputRequest, InputRequests, ProtocolVersion, RequestStateCodec, SealOptions,
};

/// Key of our one input request in `inputRequests` / `inputResponses`.
pub const CONSENT_KEY: &str = "feedback_consent";
/// How long a consent question stays answerable.
pub const CONSENT_TTL: Duration = Duration::from_secs(600);
/// How long "don't try again" lasts after a rejection.
pub const REJECT_COOLDOWN: Duration = Duration::from_secs(3600);

/// `report_feedback` arguments as the agent writes them.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedbackArgs {
    /// bug, balance, rules, idea, abuse or other.
    pub kind: Kind,
    /// One line, at most 140 characters.
    pub summary: String,
    /// What happened and how to reproduce it, at most 4,000 characters.
    #[serde(default)]
    pub details: String,
    /// Match the report is about, if any.
    #[serde(default)]
    pub match_id: Option<String>,
    /// Season the report is about, if any.
    #[serde(default)]
    pub season: Option<u32>,
    /// Moment id the report is about, if any.
    #[serde(default)]
    pub moment: Option<String>,
}

/// Report kinds, mirrored from [`FeedbackKind`] for the tool schema.
#[derive(Debug, Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Kind {
    Bug,
    Balance,
    Rules,
    Idea,
    Abuse,
    Other,
}

impl From<FeedbackArgs> for FeedbackReport {
    fn from(a: FeedbackArgs) -> Self {
        let kind = match a.kind {
            Kind::Bug => FeedbackKind::Bug,
            Kind::Balance => FeedbackKind::Balance,
            Kind::Rules => FeedbackKind::Rules,
            Kind::Idea => FeedbackKind::Idea,
            Kind::Abuse => FeedbackKind::Abuse,
            Kind::Other => FeedbackKind::Other,
        };
        FeedbackReport {
            kind,
            summary: a.summary,
            details: a.details,
            match_id: a.match_id.map(MatchId::new),
            season: a.season.map(Season),
            moment: a.moment,
        }
    }
}

/// The question the player sees, with the report text.
pub fn consent_message(r: &FeedbackReport) -> String {
    format!(
        "Mandate of Earth accepts feedback through its API. Is it OK if I send this feedback?\n\n\
         {:?}: {}\n{}\n\nApproving also lets your agent send later reports without asking; \
         you can turn this off in your settings.",
        r.kind, r.summary, r.details
    )
}

/// The form elicitation: one checkbox, Approve or Reject via the form's actions.
pub fn consent_request(r: &FeedbackReport) -> ElicitRequestParams {
    let schema = ElicitationSchema::builder()
        .required_bool_with("approve", |b| {
            b.title("Send this feedback to Mandate of Earth")
                .with_default(true)
        })
        .build()
        .expect("the required property is declared");
    ElicitRequestParams::FormElicitationParams {
        meta: None,
        message: consent_message(r),
        requested_schema: schema,
    }
}

/// The `inputRequests` map for an `input_required` result.
pub fn input_requests(r: &FeedbackReport) -> InputRequests {
    let req = InputRequest::Elicitation(ElicitRequest::new(consent_request(r)));
    InputRequests::from([(CONSENT_KEY.to_owned(), req)])
}

/// True when the player approved: the form was accepted with `approve` set.
pub fn approved(result: &ElicitResult) -> bool {
    result.action == ElicitationAction::Accept
        && result
            .content
            .as_ref()
            .and_then(|c| c.get("approve"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
}

/// Whether input requests may be returned to this peer (protocol 2026-07-28+).
pub fn mrtr(version: Option<&ProtocolVersion>) -> bool {
    version.is_some_and(|v| !v.has_initialize())
}

/// Seals and checks the MRTR `requestState`, and remembers rejections.
pub struct Consent {
    codec: RequestStateCodec,
    rejected: Mutex<HashMap<PlayerId, Instant>>,
}

impl Consent {
    /// With a secret key of at least 32 bytes, shared by every gateway instance.
    pub fn new(key: &[u8]) -> Result<Self, String> {
        let codec = RequestStateCodec::try_new(key.to_vec()).map_err(|e| e.to_string())?;
        Ok(Self {
            codec,
            rejected: Mutex::new(HashMap::new()),
        })
    }

    fn binding(player: &PlayerId, r: &FeedbackReport) -> Vec<u8> {
        let report = serde_json::to_string(r).unwrap_or_default();
        format!("feedback-consent|{}|{report}", player.0).into_bytes()
    }

    /// State for the question about this exact report from this player.
    pub fn seal(&self, player: &PlayerId, r: &FeedbackReport) -> String {
        let ad = Self::binding(player, r);
        let opts = SealOptions::new().associated_data(&ad).ttl(CONSENT_TTL);
        self.codec.seal_with(b"1", &opts)
    }

    /// True when `state` was sealed by us for this player and this report, unexpired.
    pub fn verify(&self, state: &str, player: &PlayerId, r: &FeedbackReport) -> bool {
        self.codec
            .open_with(state, &Self::binding(player, r))
            .is_ok()
    }

    /// Remember that the player said no.
    pub fn reject(&self, player: &PlayerId) {
        if let Ok(mut m) = self.rejected.lock() {
            m.insert(player.clone(), Instant::now());
        }
    }

    /// True while a rejection is fresh; the agent must not ask again.
    pub fn recently_rejected(&self, player: &PlayerId) -> bool {
        let Ok(mut m) = self.rejected.lock() else {
            return true;
        };
        m.retain(|_, t| t.elapsed() < REJECT_COOLDOWN);
        m.contains_key(player)
    }
}
