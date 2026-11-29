//! Public spectator feed for the watch page (`/board/?match=`).
//!
//! Read-only and unauthenticated. It carries only the public snapshot
//! (seasons, seat colours and kinds, region owners, result) and the public
//! events; charters, policies, private reasons and players never appear.

use crate::{blocking, limited, validate, ApiError, AppState, ClientIp, BAD_REQUEST};
use axum::extract::{Path, State};
use axum::http::{StatusCode, Uri};
use axum::{Extension, Json};
use mandate_types::{Error, Event, MatchId};
use serde_json::{json, Value};
use std::sync::Arc;

/// Events returned per poll at most; the next poll continues from `cursor`.
const MAX_EVENTS: usize = 200;
/// Polls per IP per minute (a poll every 2 seconds, plus slack).
const POLLS_PER_MINUTE: u32 = 40;

/// `cursor=N` from the query string; 0 when absent, `None` when malformed.
fn cursor(uri: &Uri) -> Option<u64> {
    let Some(q) = uri.query() else {
        return Some(0);
    };
    match q.split('&').find_map(|kv| kv.strip_prefix("cursor=")) {
        None => Some(0),
        Some(v) => v.parse().ok(),
    }
}

/// `GET /v1/matches/{id}/spectate?cursor=N`: `{state, events, cursor}`. Before
/// the match starts `state` is null and the events hold its start time.
pub async fn spectate(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    uri: Uri,
    Extension(ClientIp(ip)): Extension<ClientIp>,
) -> Result<Json<Value>, ApiError> {
    let from = cursor(&uri).ok_or(BAD_REQUEST)?;
    if !validate::match_id(&id) {
        return Err(BAD_REQUEST);
    }
    limited(&st, format!("spectate:{ip}"), POLLS_PER_MINUTE, 60)?;
    let matches = st.matches.clone().ok_or(not_found())?;
    let id = MatchId::new(id);
    let (state, events) = blocking(move || {
        let events = matches.events_since(&id, from)?;
        let state = match matches.state(&id) {
            Ok(s) => Some(s),
            Err(Error::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        Ok((state, events))
    })
    .await?
    .map_err(|e| match e {
        Error::NotFound(_) => not_found(),
        _ => ApiError(StatusCode::BAD_GATEWAY, "upstream", None),
    })?;
    // The cursor counts every event read, so seat-only events are skipped
    // over rather than re-read on the next poll.
    let read = events.len().min(MAX_EVENTS);
    let cursor = from + read as u64;
    let events: Vec<_> = events.into_iter().take(read).filter(public).collect();
    Ok(Json(
        json!({ "state": state, "events": events, "cursor": cursor }),
    ))
}

/// Events a spectator may see. Anything else, such as a seat's Red Phone
/// draft or its commander's pick, is for that seat's owner only; a new
/// event kind stays hidden until it is listed here.
fn public(e: &Event) -> bool {
    matches!(
        e,
        Event::SeasonStarted(..)
            | Event::MomentOpened(_)
            | Event::TerritoryChanged(..)
            | Event::MatchEnded(_)
            | Event::MatchStarting(..)
            | Event::MomentClosed(..)
            | Event::Statement(..)
    )
}

fn not_found() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "not_found", None)
}
