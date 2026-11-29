//! Server-sent event stream of a match, for spectators and the website.

use crate::{authed, validate, ApiError, AppState, BAD_REQUEST};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as Sse, KeepAlive, Sse as SseResponse};
use axum::response::IntoResponse;
use futures_util::stream::{self, Stream, StreamExt};
use mandate_types::{Error, Event, MatchId, PlayerId};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Open-stream counts per player, so one account cannot hold unlimited connections.
#[derive(Default)]
pub struct Streams(Mutex<HashMap<PlayerId, usize>>);

struct Slot {
    st: Arc<AppState>,
    player: PlayerId,
}

impl Slot {
    fn take(st: &Arc<AppState>, player: &PlayerId) -> Option<Slot> {
        let mut m = st.streams.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = m.entry(player.clone()).or_insert(0);
        if *n >= st.cfg.sse_per_player {
            return None;
        }
        *n += 1;
        Some(Slot {
            st: st.clone(),
            player: player.clone(),
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut m = self.st.streams.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&self.player) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(&self.player);
            }
        }
    }
}

struct Cursor {
    id: MatchId,
    next: u64,
    ticks: u64,
    done: bool,
    _slot: Slot,
}

/// `GET /v1/matches/{id}/events`: signed-in players only. Resume with the `Last-Event-ID` header.
pub async fn events(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    h: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (_, player) = authed(&st, &h)?;
    if !validate::match_id(&id) {
        return Err(BAD_REQUEST);
    }
    let start = match h.get("last-event-id") {
        None => 0,
        Some(v) => v
            .to_str()
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or(BAD_REQUEST)?,
    };
    let matches = st
        .matches
        .clone()
        .ok_or(ApiError(StatusCode::NOT_FOUND, "not_found", None))?;
    let id = MatchId::new(id);
    // An ended match is read from the log store (blocking Postgres): never on an async worker.
    let first = {
        let (m, id) = (matches.clone(), id.clone());
        crate::blocking(move || m.events_since(&id, start).map(|_| ())).await?
    };
    match first {
        Ok(_) => {}
        Err(Error::NotFound(_)) => return Err(ApiError(StatusCode::NOT_FOUND, "not_found", None)),
        Err(_) => return Err(ApiError(StatusCode::BAD_GATEWAY, "upstream", None)),
    }
    let slot = Slot::take(&st, &player).ok_or(ApiError(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_streams",
        Some(5),
    ))?;
    let poll = Duration::from_millis(st.cfg.sse_poll_ms.max(10));
    let max_ticks = st.cfg.sse_max_secs * 1000 / poll.as_millis() as u64;
    let state = Cursor {
        id,
        next: start,
        ticks: 0,
        done: false,
        _slot: slot,
    };
    Ok(
        SseResponse::new(stream_events(matches, state, poll, max_ticks))
            .keep_alive(KeepAlive::default()),
    )
}

fn stream_events(
    matches: Arc<dyn mandate_types::services::MatchService + Send + Sync>,
    state: Cursor,
    poll: Duration,
    max_ticks: u64,
) -> impl Stream<Item = Result<Sse, Infallible>> {
    stream::unfold((matches, state), move |(m, mut c)| async move {
        if c.done || c.ticks >= max_ticks {
            return None;
        }
        if c.ticks > 0 {
            tokio::time::sleep(poll).await;
        }
        c.ticks += 1;
        let (mm, id, next) = (m.clone(), c.id.clone(), c.next);
        let batch = match crate::blocking(move || mm.events_since(&id, next)).await {
            Ok(Ok(b)) => b,
            _ => return None,
        };
        let mut out = Vec::new();
        for ev in batch.into_iter().take(100) {
            c.next += 1;
            c.done |= matches!(ev, Event::MatchEnded(_));
            // Red Phone drafts and calls belong to the seat owner only.
            if matches!(ev, Event::DraftReady(..) | Event::CommanderPicked(..)) {
                continue;
            }
            if let Ok(e) = Sse::default().id(c.next.to_string()).json_data(&ev) {
                out.push(Ok(e));
            }
        }
        Some((stream::iter(out), (m, c)))
    })
    .flatten()
}
