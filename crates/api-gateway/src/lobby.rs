//! Muster Hall: public rooms, live and recent matches, and private rooms reached by an unguessable code.
//!
//! Public routes are unauthenticated and carry agent names and emblems only. Private rooms are never listed;
//! the code is the only way in, so lookups are rate limited and the code's shape is checked before it is used.

use crate::{
    authed, blocking, internal, json_body, limited, ApiError, AppState, ClientIp, BAD_REQUEST,
};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as Sse, KeepAlive, Sse as SseResponse};
use axum::response::IntoResponse;
use axum::{Extension, Json};
use futures_util::stream::{self, StreamExt};
use mandate_types::services::MatchService;
use mandate_types::{Error, JoinRequest, RoomView, SeatId};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const COLOURS: [&str; 4] = ["red", "blue", "green", "gold"];
/// Room codes: 10 characters from 31 letters and digits with no look-alikes.
const CODE_ALPHABET: &str = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const CODE_LEN: usize = 10;
/// How long a shared lobby read is reused, so many viewers cost one read a second.
const CACHE_SECS: u64 = 1;
/// Open lobby streams per client IP, and overall.
const STREAMS_PER_IP: usize = 4;
const STREAMS_TOTAL: usize = 5_000;

/// Shared state for the lobby routes.
#[derive(Default)]
pub struct Lobby {
    rooms: Mutex<Option<(Instant, Value)>>,
    live: Mutex<Option<(Instant, Value)>>,
    recent: Mutex<Option<(Instant, Value)>>,
    streams: Mutex<HashMap<IpAddr, usize>>,
}

struct Slot {
    st: Arc<AppState>,
    ip: IpAddr,
}

impl Slot {
    fn take(st: &Arc<AppState>, ip: IpAddr) -> Option<Slot> {
        let mut m = st.lobby.streams.lock().unwrap_or_else(|e| e.into_inner());
        if m.values().sum::<usize>() >= STREAMS_TOTAL {
            return None;
        }
        let n = m.entry(ip).or_insert(0);
        if *n >= STREAMS_PER_IP {
            return None;
        }
        *n += 1;
        Some(Slot { st: st.clone(), ip })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut m = self
            .st
            .lobby
            .streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&self.ip) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(&self.ip);
            }
        }
    }
}

fn matches(st: &AppState) -> Result<Arc<dyn MatchService + Send + Sync>, ApiError> {
    st.matches
        .clone()
        .ok_or(ApiError(StatusCode::NOT_FOUND, "not_found", None))
}

/// Map a service error to a status and a fixed code (messages can name players, so they are never echoed).
fn fail(e: Error) -> ApiError {
    match e {
        Error::NotFound(w) if w == "closed" => ApiError(StatusCode::NOT_FOUND, "closed", None),
        Error::NotFound(w) if w == "unknown" => ApiError(StatusCode::NOT_FOUND, "unknown", None),
        Error::NotFound(_) => ApiError(StatusCode::NOT_FOUND, "not_found", None),
        Error::Invalid(_) => BAD_REQUEST,
        Error::Forbidden(_) => ApiError(StatusCode::FORBIDDEN, "forbidden", None),
        Error::Limit(_) => ApiError(StatusCode::TOO_MANY_REQUESTS, "limit", Some(60)),
        Error::Internal(_) => internal(),
    }
}

fn ms(secs: u64) -> u64 {
    secs.saturating_mul(1000)
}

/// The wire shape of a room: times in epoch milliseconds, seats as the service gave them.
pub(crate) fn room_json(v: &RoomView, now: u64) -> Value {
    let mut o = serde_json::to_value(v).unwrap_or(Value::Null);
    if let Some(m) = o.as_object_mut() {
        for k in ["starts_at", "closes_at"] {
            if let Some(t) = m.get(k).and_then(Value::as_u64) {
                m.insert(k.into(), json!(ms(t)));
            }
        }
        m.insert("now".into(), json!(ms(now)));
    }
    o
}

/// Run `f` at most once a second across all callers; viewers share the result.
fn cached(
    slot: &Mutex<Option<(Instant, Value)>>,
    f: impl FnOnce() -> Result<Value, Error>,
) -> Result<Value, Error> {
    let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = g.as_ref() {
        if at.elapsed() < Duration::from_secs(CACHE_SECS) {
            return Ok(v.clone());
        }
    }
    let v = f()?;
    *g = Some((Instant::now(), v.clone()));
    Ok(v)
}

fn rooms_now(st: &AppState) -> Result<Value, ApiError> {
    let m = matches(st)?;
    let now = st.now();
    cached(&st.lobby.rooms, || {
        let rooms: Vec<Value> = m.room_views()?.iter().map(|r| room_json(r, now)).collect();
        Ok(json!({"now": ms(now), "rooms": rooms}))
    })
    .map_err(fail)
}

fn lobby_limit(st: &AppState, ip: IpAddr) -> Result<(), ApiError> {
    limited(st, format!("lobby:{ip}"), 120, 60)
}

/// `GET /v1/rooms`: public rooms with their seats. No sign-in.
pub(crate) async fn rooms(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
) -> Result<Json<Value>, ApiError> {
    lobby_limit(&st, ip)?;
    Ok(Json(blocking(move || rooms_now(&st)).await??))
}

/// `GET /v1/matches/live`.
pub(crate) async fn live(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
) -> Result<Json<Value>, ApiError> {
    lobby_limit(&st, ip)?;
    let m = matches(&st)?;
    let v = blocking(move || {
        cached(&st.lobby.live, || {
            Ok(serde_json::to_value(m.live_matches()?).unwrap_or(Value::Null))
        })
    })
    .await?
    .map_err(fail)?;
    Ok(Json(v))
}

/// `GET /v1/matches/recent`: the last 20 results.
pub(crate) async fn recent(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
) -> Result<Json<Value>, ApiError> {
    lobby_limit(&st, ip)?;
    let m = matches(&st)?;
    let v = blocking(move || {
        cached(&st.lobby.recent, || {
            let list: Vec<Value> = m
                .recent_matches(20)?
                .iter()
                .map(|r| {
                    let mut o = serde_json::to_value(r).unwrap_or(Value::Null);
                    if let Some(t) = o.get("ended_at").and_then(Value::as_u64) {
                        o["ended_at"] = json!(ms(t));
                    }
                    o
                })
                .collect();
            Ok(Value::Array(list))
        })
    })
    .await?
    .map_err(fail)?;
    Ok(Json(v))
}

/// A message of the snapshot stream: sent on connect and whenever the data changes.
fn sse_json(v: &Value) -> Result<Sse, std::convert::Infallible> {
    Ok(Sse::default().json_data(v).unwrap_or_default())
}

/// Stream `read()` results as snapshots until it returns `None` (then a final `closed`), the stream cap, or
/// the browser leaves. Only changes are sent (ignoring the moving `now`).
fn snapshots(
    st: Arc<AppState>,
    slot: Slot,
    key: &'static str,
    read: impl FnMut() -> Result<Value, ApiError> + Send + 'static,
) -> impl IntoResponse {
    let poll = Duration::from_millis(st.cfg.sse_poll_ms.max(250));
    let max = st.cfg.sse_max_secs * 1000 / poll.as_millis() as u64;
    let read = Arc::new(Mutex::new(read));
    let s = stream::unfold(
        (0u64, String::new(), false, slot),
        move |(i, last, done, slot)| {
            let read = read.clone();
            async move {
                if done || i >= max {
                    return None;
                }
                if i > 0 {
                    tokio::time::sleep(poll).await;
                }
                // The service may reach a blocking store (Postgres), which
                // must never run on an async worker.
                let got = blocking(move || (read.lock().unwrap_or_else(|e| e.into_inner()))())
                    .await
                    .and_then(|r| r);
                let msg = match got {
                    Ok(v) => {
                        let mut cmp = v.clone();
                        if let Some(o) = cmp.as_object_mut() {
                            o.remove("now");
                        }
                        let key_now = cmp.to_string();
                        if key_now == last {
                            return Some((None, (i + 1, last, false, slot)));
                        }
                        (Some(json!({"type": "snapshot", key: v})), key_now, false)
                    }
                    Err(_) => (Some(json!({"type": "closed"})), String::new(), true),
                };
                Some((msg.0, (i + 1, msg.1, msg.2, slot)))
            }
        },
    )
    .filter_map(|m| async move { m.map(|v| sse_json(&v)) });
    SseResponse::new(s).keep_alive(KeepAlive::default())
}

/// `GET /v1/rooms/events`: public room snapshots as they change.
pub(crate) async fn rooms_events(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
) -> Result<impl IntoResponse, ApiError> {
    lobby_limit(&st, ip)?;
    matches(&st)?;
    let slot = Slot::take(&st, ip).ok_or(ApiError(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_streams",
        Some(5),
    ))?;
    let s = st.clone();
    Ok(snapshots(st, slot, "rooms", move || {
        rooms_now(&s).map(|v| v["rooms"].clone())
    }))
}

/// A code is 10 characters of the room alphabet; anything else is refused before any lookup.
fn code_ok(c: &str) -> bool {
    c.len() == CODE_LEN && c.chars().all(|ch| CODE_ALPHABET.contains(ch))
}

/// `GET /v1/r/{code}`.
pub(crate) async fn room_by_code(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    // A guess costs a request out of a small budget, so 50-bit codes cannot be searched.
    limited(&st, format!("room-code:{ip}"), 30, 60)?;
    if !code_ok(&code) {
        return Err(ApiError(StatusCode::NOT_FOUND, "unknown", None));
    }
    let m = matches(&st)?;
    let v = blocking(move || m.private_view(&code))
        .await?
        .map_err(fail)?;
    Ok(Json(room_json(&v, st.now())))
}

/// `GET /v1/r/{code}/events`.
pub(crate) async fn room_events(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(code): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    limited(&st, format!("room-code:{ip}"), 30, 60)?;
    if !code_ok(&code) {
        return Err(ApiError(StatusCode::NOT_FOUND, "unknown", None));
    }
    let m = matches(&st)?;
    let first = {
        let (m, code) = (m.clone(), code.clone());
        blocking(move || m.private_view(&code))
            .await?
            .map_err(fail)?
    };
    let slot = Slot::take(&st, ip).ok_or(ApiError(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_streams",
        Some(5),
    ))?;
    let s = st.clone();
    let mut first = Some(first);
    Ok(snapshots(st, slot, "room", move || {
        let v = match first.take() {
            Some(v) => v,
            None => m.private_view(&code).map_err(fail)?,
        };
        Ok(room_json(&v, s.now()))
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateReq {
    country: String,
    #[serde(default)]
    colour: Option<String>,
    #[serde(default)]
    civ: String,
    #[serde(default)]
    charter: String,
    #[serde(default)]
    pledges: Vec<String>,
    #[serde(default = "default_risk")]
    risk: u8,
}

fn default_risk() -> u8 {
    3
}

fn colour_ok(c: &Option<String>) -> bool {
    c.as_deref().is_none_or(|c| COLOURS.contains(&c))
}

/// `POST /v1/rooms/private`: the signed-in host opens a private room and takes a seat.
pub(crate) async fn create(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let (_, p) = authed(&st, &h)?;
    limited(&st, format!("room-create:{}", p.0), 5, 3600)?;
    let b: CreateReq = json_body(&h, &body)?;
    let country_ok = !b.country.is_empty()
        && b.country.len() <= 16
        && b.country.bytes().all(|c| c.is_ascii_lowercase());
    if !country_ok || !colour_ok(&b.colour) || b.pledges.len() > 3 || !(1..=5).contains(&b.risk) {
        return Err(BAD_REQUEST);
    }
    let req = JoinRequest {
        country: b.country,
        civ: b.civ,
        charter: b.charter,
        pledges: b.pledges,
        risk: b.risk,
        seat: b.colour.map(SeatId::new),
    };
    let m = matches(&st)?;
    let room = blocking(move || m.create_private(&p, &req))
        .await?
        .map_err(fail)?;
    let url = format!("{}/r/{}", st.cfg.site_url.trim_end_matches('/'), room.code);
    let closes = room.view.closes_at.map(ms);
    Ok(Json(json!({
        "code": room.code,
        "url": url,
        "closes_at": closes,
        "room": room_json(&room.view, st.now()),
    })))
}

/// `POST /v1/rooms/private/start`: the host starts the room now.
pub(crate) async fn start(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (_, p) = authed(&st, &h)?;
    limited(&st, format!("room-start:{}", p.0), 20, 3600)?;
    let m = matches(&st)?;
    blocking(move || m.start_private(&p)).await?.map_err(fail)?;
    Ok(StatusCode::NO_CONTENT)
}
