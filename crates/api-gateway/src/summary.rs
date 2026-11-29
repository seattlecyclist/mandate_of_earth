//! `GET /v1/matches/{id}/summary`: the public timeline card of an ended match (turning points, score, swings).
//!
//! Public and read-only. Pledges are private to their owners, so the public route always returns them empty.
//! An ended match never changes, so each answer is kept (a small bounded set) instead of replaying the log again.

use crate::{blocking, limited, validate, ApiError, AppState, ClientIp, BAD_REQUEST};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use mandate_types::summary::match_summary;
use mandate_types::{Error, MatchId};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Reads per IP per minute (the same budget as the spectate feed).
const PER_MINUTE: u32 = 40;
/// Kept answers; past this an arbitrary one is dropped to make room.
const KEEP: usize = 256;

/// Finished-match summaries, by match id.
#[derive(Default)]
pub struct Summaries(Mutex<HashMap<String, Value>>);

fn not_found() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "not_found", None)
}

pub(crate) async fn summary(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
) -> Result<Json<Value>, ApiError> {
    if !validate::match_id(&id) {
        return Err(BAD_REQUEST);
    }
    limited(&st, format!("summary:{ip}"), PER_MINUTE, 60)?;
    if let Some(v) = st
        .summaries
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
    {
        return Ok(Json(v.clone()));
    }
    let matches = st.matches.clone().ok_or(not_found())?;
    let mid = MatchId::new(id.clone());
    let v = blocking(move || {
        let state = matches.state(&mid)?;
        if !state.ended {
            return Err(Error::NotFound("not ended".into()));
        }
        let seasons = matches.replay_seasons(&mid)?;
        let mut v = serde_json::to_value(match_summary(&state, &seasons))
            .map_err(|_| Error::Internal("summary".into()))?;
        v["pledges"] = json!([]);
        Ok(v)
    })
    .await?
    .map_err(|e| match e {
        Error::NotFound(_) => not_found(),
        _ => ApiError(StatusCode::BAD_GATEWAY, "upstream", None),
    })?;
    let mut m = st.summaries.0.lock().unwrap_or_else(|e| e.into_inner());
    if m.len() >= KEEP {
        if let Some(k) = m.keys().next().cloned() {
            m.remove(&k);
        }
    }
    m.insert(id, v.clone());
    Ok(Json(v))
}
