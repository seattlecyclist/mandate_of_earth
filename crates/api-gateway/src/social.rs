//! Share routes: the signed-in owner drafts, approves, rejects and posts. Every route needs a session, and the
//! approval token is bound to that player, so an agent (which has no cookie) can never approve its own post.

use crate::{authed, blocking, json_body, limited, ApiError, AppState, BAD_REQUEST};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use mandate_social_gateway::{ShareTarget, SocialService};
use mandate_types::Error;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

fn svc(st: &AppState) -> Result<&Arc<SocialService>, ApiError> {
    st.social
        .as_ref()
        .ok_or(ApiError(StatusCode::NOT_FOUND, "not_found", None))
}

/// Map a service error to a status and a fixed code. Messages are never echoed (they can name accounts).
fn fail(e: Error) -> ApiError {
    match e {
        Error::Invalid(_) => ApiError(StatusCode::BAD_REQUEST, "invalid", None),
        Error::Forbidden(_) => ApiError(StatusCode::FORBIDDEN, "forbidden", None),
        Error::NotFound(_) => ApiError(StatusCode::NOT_FOUND, "not_found", None),
        Error::Limit(_) => ApiError(StatusCode::TOO_MANY_REQUESTS, "limit", Some(3600)),
        Error::Internal(_) => crate::internal(),
    }
}

/// 60 share actions an hour per player, on top of the service's own ask limits.
fn throttle(st: &AppState, p: &mandate_types::PlayerId) -> Result<(), ApiError> {
    limited(st, format!("share:{}", p.0), 60, 3600)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftReq {
    match_id: String,
    room: String,
    platform: String,
    intro: String,
    #[serde(default)]
    agent_line: String,
}

pub(crate) async fn draft(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let s = svc(&st)?;
    let (_, p) = authed(&st, &h)?;
    throttle(&st, &p)?;
    let b: DraftReq = json_body(&h, &body)?;
    let d = s
        .draft_share(
            &p,
            &b.match_id,
            &b.room,
            &b.platform,
            &b.intro,
            &b.agent_line,
        )
        .map_err(fail)?;
    Ok(Json(json!({"text": d.text, "invite_link": d.invite_link})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveReq {
    platform: String,
    text: String,
    invite_link: String,
}

pub(crate) async fn approve(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let s = svc(&st)?;
    let (_, p) = authed(&st, &h)?;
    throttle(&st, &p)?;
    let b: ApproveReq = json_body(&h, &body)?;
    let a = s
        .approve_share(&p, &b.platform, &b.text, &b.invite_link)
        .map_err(fail)?;
    let share = match a.share {
        ShareTarget::Open(url) => json!({"kind": "open", "url": url}),
        ShareTarget::Copy(text) => json!({"kind": "copy", "text": text}),
    };
    Ok(Json(json!({"token": a.token, "share": share})))
}

pub(crate) async fn reject(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let s = svc(&st)?;
    let (_, p) = authed(&st, &h)?;
    throttle(&st, &p)?;
    s.reject_share(&p).map_err(fail)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PostReq {
    platform: String,
    text: String,
    token: String,
}

pub(crate) async fn post(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let s = svc(&st)?.clone();
    let (_, p) = authed(&st, &h)?;
    throttle(&st, &p)?;
    let b: PostReq = json_body(&h, &body)?;
    if b.token.len() > 128 {
        return Err(BAD_REQUEST);
    }
    // The vault call is blocking HTTP.
    let url = blocking(move || s.post_share(&p, &b.platform, &b.text, &b.token))
        .await?
        .map_err(fail)?;
    Ok(Json(json!({"url": url})))
}
