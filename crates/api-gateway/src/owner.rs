//! Owner coaching routes. The gateway checks nothing about the seat itself: the per-seat owner token is minted
//! and verified by the match service, and every bad token looks the same (a plain 401), so tokens cannot be probed.

use crate::{blocking, json_body, limited, validate, ApiError, AppState, ClientIp, BAD_REQUEST};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use mandate_types::{Error, MatchId};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

/// Owner tokens are short opaque strings; anything else is refused before the match service sees it.
const MAX_TOKEN: usize = 128;
/// A directive is one line.
const MAX_DIRECTIVE: usize = 140;

const UNAUTHORIZED: ApiError = ApiError(StatusCode::UNAUTHORIZED, "unauthorized", None);

fn token(h: &HeaderMap) -> Result<String, ApiError> {
    let t = h
        .get("x-owner-token")
        .and_then(|v| v.to_str().ok())
        .ok_or(UNAUTHORIZED)?;
    if t.is_empty() || t.len() > MAX_TOKEN || !t.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(UNAUTHORIZED);
    }
    Ok(t.to_string())
}

fn fail(e: Error) -> ApiError {
    match e {
        Error::Forbidden(_) => UNAUTHORIZED,
        Error::NotFound(_) => ApiError(StatusCode::NOT_FOUND, "not_found", None),
        Error::Invalid(_) => BAD_REQUEST,
        Error::Limit(_) => ApiError(StatusCode::TOO_MANY_REQUESTS, "limit", Some(10)),
        Error::Internal(_) => crate::internal(),
    }
}

/// Never cached: it carries a player's private reasoning.
fn no_store(mut r: Response) -> Response {
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `GET /v1/matches/{id}/owner`.
pub(crate) async fn view(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(id): Path<String>,
    h: HeaderMap,
) -> Result<Response, ApiError> {
    limited(&st, format!("owner-ip:{ip}"), 90, 60)?;
    if !validate::match_id(&id) {
        return Err(BAD_REQUEST);
    }
    let t = token(&h)?;
    let m = st
        .matches
        .clone()
        .ok_or(ApiError(StatusCode::NOT_FOUND, "not_found", None))?;
    let id = MatchId::new(id);
    let text = blocking(move || m.owner_view(&id, &t))
        .await?
        .map_err(fail)?;
    // The service hands over JSON text; refuse anything that is not.
    let v: Value = serde_json::from_str(&text).map_err(|_| crate::internal())?;
    Ok(no_store(Json(v).into_response()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Directive {
    text: String,
}

/// `POST /v1/matches/{id}/directive`: `{text}`, up to 140 characters. 202 when accepted.
pub(crate) async fn directive(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(id): Path<String>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    limited(&st, format!("owner-dir-ip:{ip}"), 30, 60)?;
    if !validate::match_id(&id) {
        return Err(BAD_REQUEST);
    }
    let t = token(&h)?;
    let b: Directive = json_body(&h, &body)?;
    let text = b.text.trim().to_string();
    if text.is_empty() || text.chars().count() > MAX_DIRECTIVE {
        return Err(BAD_REQUEST);
    }
    let m = st
        .matches
        .clone()
        .ok_or(ApiError(StatusCode::NOT_FOUND, "not_found", None))?;
    let id = MatchId::new(id);
    blocking(move || m.owner_directive(&id, &t, &text))
        .await?
        .map_err(fail)?;
    Ok(no_store(StatusCode::ACCEPTED.into_response()))
}
