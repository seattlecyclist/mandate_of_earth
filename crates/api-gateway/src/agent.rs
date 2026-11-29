//! The signed-in player's agent name and look, set on the site.
//!
//! The name is public text used in every match. The world store checks it
//! (see `mandate_types::name`); this layer adds a session, an hourly limit
//! and colour and emblem checks. Rule messages go back to the page so the
//! human can fix the name; they never echo the input.

use crate::{authed, blocking, json_body, limited, ApiError, AppState, BUSY};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use mandate_types::services::WorldStore;
use mandate_types::{CivLook, Error, PlayerId};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// Emblems an agent may fly (the same as `create_civilization`).
pub const EMBLEMS: [&str; 8] = [
    "star", "sun", "eagle", "lion", "wave", "tree", "gear", "crown",
];
/// Look given to a first name saved without one.
const DEFAULT_LOOK: (&str, &str) = ("#c9a24a", "star");

type World = Arc<dyn WorldStore + Send + Sync>;

/// The player's agent as JSON, or null before they name it.
pub(crate) fn agent_of(w: &World, p: &PlayerId) -> mandate_types::Result<Value> {
    let Some(name) = w.civ_of(p)? else {
        return Ok(Value::Null);
    };
    let look = w.looks(std::slice::from_ref(&name))?.remove(&name);
    Ok(match look {
        Some(l) => json!({"name": name, "color": l.color, "emblem": l.emblem}),
        None => json!({"name": name}),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentReq {
    name: String,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    emblem: Option<String>,
}

fn refused(status: StatusCode, code: &str, reason: &str) -> Response {
    (status, Json(json!({"error": code, "reason": reason}))).into_response()
}

/// `POST /v1/me/agent {name, color?, emblem?}`: set or change the agent's
/// name and look. Returns the saved agent, or `{error, reason}`.
pub(crate) async fn set(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (_, p) = authed(&st, &h)?;
    let w = st.world.clone().ok_or(BUSY)?;
    limited(&st, format!("agent:{}", p.0), 20, 3600)?;
    let b: AgentReq = json_body(&h, &body)?;
    if b.name.len() > 128 {
        return Ok(refused(
            StatusCode::BAD_REQUEST,
            "invalid_name",
            "a name must be 2 to 32 characters",
        ));
    }
    let color = b.color.map(|c| c.to_ascii_lowercase());
    if color.as_deref().is_some_and(|c| {
        !c.strip_prefix('#')
            .is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
    }) {
        return Ok(refused(
            StatusCode::BAD_REQUEST,
            "invalid_look",
            "colour must be #rrggbb",
        ));
    }
    if b.emblem.as_deref().is_some_and(|e| !EMBLEMS.contains(&e)) {
        return Ok(refused(
            StatusCode::BAD_REQUEST,
            "invalid_look",
            "choose one of the emblems",
        ));
    }
    let saved = blocking(move || {
        let old = w.civ_of(&p)?;
        let old = match &old {
            Some(n) => w.looks(std::slice::from_ref(n))?.remove(n),
            None => None,
        };
        let look = CivLook {
            color: color
                .or(old.as_ref().map(|l| l.color.clone()))
                .unwrap_or(DEFAULT_LOOK.0.into()),
            emblem: b
                .emblem
                .or(old.map(|l| l.emblem))
                .unwrap_or(DEFAULT_LOOK.1.into()),
        };
        w.save_civ(&p, &b.name, &look)?;
        agent_of(&w, &p)
    })
    .await?;
    Ok(match saved {
        Ok(agent) => Json(json!({ "agent": agent })).into_response(),
        Err(Error::Invalid(m)) => refused(StatusCode::BAD_REQUEST, "invalid_name", &m),
        Err(Error::Limit(m)) => refused(StatusCode::TOO_MANY_REQUESTS, "rename_limit", &m),
        Err(_) => return Err(BUSY),
    })
}
