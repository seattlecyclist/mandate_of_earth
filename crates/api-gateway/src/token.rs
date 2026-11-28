//! `POST /oauth/token`: authorization code (PKCE) and refresh token grants.
//!
//! Refresh tokens rotate on every use and belong to a family. Presenting a refresh token that was already used, or
//! an authorization code that was already redeemed, means two parties hold it, so the whole family is revoked.

use crate::authz::{pkce_ok, SCOPE};
use crate::oauth::{oauth, ACCESS_TTL};
use crate::store::{hash, random_secret, Hash};
use crate::{limited, ApiError, AppState, ClientIp, BAD_REQUEST};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::{Extension, Json};
use mandate_types::PlayerId;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const REFRESH_TTL: u64 = 30 * 24 * 3600;
const CAP: usize = 100_000;

struct Family {
    player: PlayerId,
    client_id: String,
    exp: u64,
}

struct Refresh {
    family: String,
    used: bool,
    exp: u64,
}

#[derive(Default)]
struct Inner {
    families: HashMap<String, Family>,
    refresh: HashMap<Hash, Refresh>,
    // redeemed code -> (family it produced, code expiry), kept so a replayed code can revoke that family
    redeemed: HashMap<Hash, (String, u64)>,
}

/// Refresh-token families and redeemed codes (in memory; Postgres later). Only hashes are held.
#[derive(Default)]
pub struct Grants(Mutex<Inner>);

impl Inner {
    fn make_room(&mut self, now: u64) {
        if self.families.len() < CAP && self.refresh.len() < CAP {
            return;
        }
        self.families.retain(|_, f| f.exp > now);
        self.refresh.retain(|_, r| r.exp > now);
        self.redeemed.retain(|_, (_, e)| *e > now);
        if self.refresh.len() >= CAP {
            // Still full of live tokens: sign out exactly the oldest tenth (they sign in again) rather than refuse everyone.
            let mut by_age: Vec<(u64, Hash)> =
                self.refresh.iter().map(|(k, v)| (v.exp, *k)).collect();
            by_age.sort_unstable();
            for (_, k) in by_age.into_iter().take(CAP / 10) {
                if let Some(r) = self.refresh.remove(&k) {
                    self.families.remove(&r.family);
                }
            }
        }
    }

    fn new_refresh(&mut self, family: &str, exp: u64) -> String {
        let secret = random_secret();
        self.refresh.insert(
            hash(&secret),
            Refresh {
                family: family.into(),
                used: false,
                exp,
            },
        );
        secret
    }
}

fn grant_error(code: &'static str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, code, None)
}

fn tokens(
    st: &AppState,
    player: &PlayerId,
    client_id: &str,
    refresh: String,
) -> Result<Json<Value>, ApiError> {
    let o = oauth(st)?;
    Ok(Json(json!({
        "access_token": o.mint_access_token(player, client_id, SCOPE, st.now()),
        "token_type": "Bearer",
        "expires_in": ACCESS_TTL,
        "refresh_token": refresh,
        "scope": SCOPE,
    })))
}

pub(crate) async fn token(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    oauth(&st)?;
    limited(&st, format!("oauth-token-ip:{ip}"), 60, 900)?;
    let ct = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !ct.starts_with("application/x-www-form-urlencoded") {
        return Err(ApiError(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            None,
        ));
    }
    let p: HashMap<String, String> = form_urlencoded::parse(&body).into_owned().collect();
    let get = |k: &str| p.get(k).map(String::as_str).ok_or(BAD_REQUEST);
    let now = st.now();
    match get("grant_type") {
        Ok("authorization_code") => {
            let (code, client_id) = (get("code")?, get("client_id")?);
            let mut g = st.grants.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(c) = st.codes.take(code, now) else {
                // A code we already exchanged was replayed: revoke what it produced.
                if let Some((fam, _)) = g.redeemed.remove(&hash(code)) {
                    g.families.remove(&fam);
                }
                return Err(grant_error("invalid_grant"));
            };
            let ok = c.client_id == client_id
                && c.redirect_uri == get("redirect_uri")?
                && pkce_ok(get("code_verifier")?, &c.challenge);
            if !ok {
                return Err(grant_error("invalid_grant"));
            }
            g.make_room(now);
            let family = random_secret();
            let exp = now + REFRESH_TTL;
            g.families.insert(
                family.clone(),
                Family {
                    player: c.player.clone(),
                    client_id: c.client_id.clone(),
                    exp,
                },
            );
            g.redeemed.insert(hash(code), (family.clone(), c.exp));
            let refresh = g.new_refresh(&family, exp);
            drop(g);
            tokens(&st, &c.player, client_id, refresh)
        }
        Ok("refresh_token") => {
            let (presented, client_id) = (get("refresh_token")?, get("client_id")?);
            let mut g = st.grants.0.lock().unwrap_or_else(|e| e.into_inner());
            let key = hash(presented);
            let (family, used, exp) = match g.refresh.get(&key) {
                Some(r) => (r.family.clone(), r.used, r.exp),
                None => return Err(grant_error("invalid_grant")),
            };
            if used {
                g.families.remove(&family); // reuse: someone else has it too
                return Err(grant_error("invalid_grant"));
            }
            let fam = g
                .families
                .get(&family)
                .filter(|f| f.client_id == client_id && f.exp > now && exp > now);
            let Some(player) = fam.map(|f| f.player.clone()) else {
                return Err(grant_error("invalid_grant"));
            };
            if p.get("scope").is_some_and(|s| s != SCOPE) {
                return Err(grant_error("invalid_scope"));
            }
            let fam_exp = g.families[&family].exp;
            if let Some(r) = g.refresh.get_mut(&key) {
                r.used = true;
            }
            g.make_room(now);
            let next = g.new_refresh(&family, fam_exp);
            drop(g);
            tokens(&st, &player, client_id, next)
        }
        Ok(_) => Err(grant_error("unsupported_grant_type")),
        Err(e) => Err(e),
    }
}
