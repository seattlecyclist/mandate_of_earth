//! OAuth authorization endpoint and consent. `/oauth/authorize` is a top-level browser redirect from the connector,
//! which our `SameSite=Strict` cookie would not accompany, so it only validates the request, signs it, and sends the
//! browser to the site's consent page. The page (same site) then calls `/v1/oauth/request` and `/v1/oauth/consent`
//! with the session cookie, and the consent answer carries the redirect back to the client with a one-time code.

use crate::oauth::{oauth, Client, OAuth};
use crate::store::{hash, random_secret, Hash};
use crate::{authed, json_body, limited, ApiError, AppState, ClientIp, BAD_REQUEST};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use mandate_types::PlayerId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const REQUEST_CONTEXT: &[u8] = b"moe-oauth-request-v1\0";
const REQUEST_TTL: u64 = 600;
const CODE_TTL: u64 = 60;
const CODE_CAP: usize = 20_000;
/// The one scope: play matches as the signed-in player.
pub const SCOPE: &str = "play";

/// A validated authorization request, signed so the consent page can carry it without server state.
#[derive(Serialize, Deserialize)]
struct AuthRequest {
    c: String,
    u: String,
    ch: String,
    st: Option<String>,
    e: u64,
}

/// What a one-time authorization code stands for.
#[allow(dead_code)] // read by the token endpoint (next change)
pub(crate) struct Code {
    pub player: PlayerId,
    pub client_id: String,
    pub redirect_uri: String,
    pub challenge: String,
    pub exp: u64,
}

/// One-time authorization codes, held only as hashes.
#[derive(Default)]
pub struct Codes(Mutex<HashMap<Hash, Code>>);

impl Codes {
    pub(crate) fn issue(&self, c: Code, now: u64) -> String {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= CODE_CAP {
            m.retain(|_, v| v.exp > now);
            if m.len() >= CODE_CAP {
                // Codes live 60 seconds: drop exactly the oldest tenth rather than refuse people.
                let mut by_age: Vec<(u64, Hash)> = m.iter().map(|(k, v)| (v.exp, *k)).collect();
                by_age.sort_unstable();
                for (_, k) in by_age.into_iter().take(CODE_CAP / 10) {
                    m.remove(&k);
                }
            }
        }
        let secret = random_secret();
        m.insert(hash(&secret), c);
        secret
    }

    /// Single use, whether or not the code turns out to be valid.
    #[allow(dead_code)] // consumed by the token endpoint
    pub(crate) fn take(&self, secret: &str, now: u64) -> Option<Code> {
        let c = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&hash(secret))?;
        (c.exp > now).then_some(c)
    }
}

fn query(uri: &Uri) -> HashMap<String, String> {
    form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
        .into_owned()
        .collect()
}

fn invalid(what: &'static str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, what, None)
}

/// `GET /oauth/authorize`: validate, sign, and hand the browser to the consent page.
pub(crate) async fn authorize(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    uri: Uri,
) -> Result<Response, ApiError> {
    let o = oauth(&st)?;
    limited(&st, format!("oauth-authorize-ip:{ip}"), 60, 900)?;
    let q = query(&uri);
    let get = |k: &str| q.get(k).map(String::as_str);
    // Anything wrong with the client or redirect URI is shown here, never redirected to (open-redirect rule).
    let client = get("client_id")
        .and_then(|c| o.verify_client_id(c))
        .ok_or(invalid("invalid_client"))?;
    let redirect = get("redirect_uri")
        .filter(|u| client.r.iter().any(|r| r == u))
        .ok_or(invalid("invalid_redirect_uri"))?;
    if get("response_type") != Some("code")
        || get("code_challenge_method") != Some("S256")
        || !get("code_challenge").is_some_and(crate::validate::token_shape)
        || get("scope").is_some_and(|s| s != SCOPE)
        || get("resource").is_some_and(|r| r != o.audience())
        || get("state").is_some_and(|s| s.len() > 512 || s.chars().any(char::is_control))
    {
        return Err(invalid("invalid_request"));
    }
    let req = AuthRequest {
        c: get("client_id").unwrap_or_default().into(),
        u: redirect.into(),
        ch: get("code_challenge").unwrap_or_default().into(),
        st: get("state").map(Into::into),
        e: st.now() + REQUEST_TTL,
    };
    let sealed = o.seal(REQUEST_CONTEXT, &req);
    let to = format!("{}/oauth/consent?request={sealed}", o.issuer());
    let mut r = StatusCode::FOUND.into_response();
    r.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&to).map_err(|_| BAD_REQUEST)?,
    );
    Ok(r)
}

fn open_request(st: &AppState, o: &OAuth, raw: &str) -> Result<(AuthRequest, Client), ApiError> {
    let req: AuthRequest = o
        .open(REQUEST_CONTEXT, raw)
        .ok_or(invalid("invalid_request"))?;
    if req.e <= st.now() {
        return Err(invalid("expired_request"));
    }
    let client = o
        .verify_client_id(&req.c)
        .ok_or(invalid("invalid_client"))?;
    Ok((req, client))
}

/// `GET /v1/oauth/request?request=...`: what the consent page shows. Signed-in players only.
pub(crate) async fn request_info(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
    uri: Uri,
) -> Result<Json<Value>, ApiError> {
    authed(&st, &h)?;
    let o = oauth(&st)?;
    let raw = query(&uri).remove("request").unwrap_or_default();
    let (req, client) = open_request(&st, o, &raw)?;
    // The name is chosen by whoever registered the client, so the page must also show where approval sends the player.
    let host = req
        .u
        .split("://")
        .nth(1)
        .and_then(|r| r.split(['/', '?']).next())
        .unwrap_or_default();
    Ok(Json(
        json!({ "client_name": client.n, "redirect_host": host, "scope": SCOPE }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Consent {
    request: String,
    approve: bool,
}

fn with_params(base: &str, params: &[(&str, &str)]) -> String {
    let mut q = form_urlencoded::Serializer::new(String::new());
    params.iter().for_each(|(k, v)| {
        q.append_pair(k, v);
    });
    format!(
        "{base}{}{}",
        if base.contains('?') { '&' } else { '?' },
        q.finish()
    )
}

/// `POST /v1/oauth/consent`: the player approves or denies; the answer is the URL to send the browser to.
pub(crate) async fn consent(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let (_, player) = authed(&st, &h)?;
    let o = oauth(&st)?;
    let c: Consent = json_body(&h, &body)?;
    let (req, _) = open_request(&st, o, &c.request)?;
    let state = req.st.clone().unwrap_or_default();
    let mut params: Vec<(&str, String)> = Vec::new();
    if c.approve {
        let code = st.codes.issue(
            Code {
                player,
                client_id: req.c.clone(),
                redirect_uri: req.u.clone(),
                challenge: req.ch.clone(),
                exp: st.now() + CODE_TTL,
            },
            st.now(),
        );
        params.push(("code", code));
    } else {
        params.push(("error", "access_denied".into()));
    }
    if req.st.is_some() {
        params.push(("state", state));
    }
    params.push(("iss", o.issuer().into()));
    let pairs: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    Ok(Json(json!({ "redirect": with_params(&req.u, &pairs) })))
}

/// PKCE S256: base64url(sha256(verifier)) must equal the challenge sent at authorize time.
#[allow(dead_code)] // used by the token endpoint
pub(crate) fn pkce_ok(verifier: &str, challenge: &str) -> bool {
    let v_ok = (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b));
    let want = B64.encode(Sha256::digest(verifier.as_bytes()));
    v_ok && want.len() == challenge.len()
        && want
            .bytes()
            .zip(challenge.bytes())
            .fold(0u8, |a, (x, y)| a | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc_7636_vector_and_rejects_others() {
        let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let c = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(pkce_ok(v, c));
        assert!(!pkce_ok("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXX", c));
        assert!(!pkce_ok("short", c));
    }

    #[test]
    fn codes_are_single_use_and_expire() {
        let codes = Codes::default();
        let mk = |exp| Code {
            player: PlayerId::new("p"),
            client_id: "c".into(),
            redirect_uri: "u".into(),
            challenge: "h".into(),
            exp,
        };
        let a = codes.issue(mk(100), 0);
        assert!(codes.take(&a, 50).is_some());
        assert!(codes.take(&a, 50).is_none());
        let b = codes.issue(mk(100), 0);
        assert!(codes.take(&b, 100).is_none());
    }
}
