//! OAuth 2.1 resource-server side of the connector (spec §19).
//!
//! The authorization server (sign-in, PKCE, client registration, refresh
//! rotation) lives in `api-gateway`. Here every MCP request must carry an
//! RFC 9068 access token: a compact JWS signed with Ed25519, audience-bound
//! to this MCP resource (RFC 8707), at most 15 minutes old. A valid token's
//! `sub` (an internal player id, never an email) is put into the request
//! extensions for [`crate::identity::player_of`]. Anything else gets a 401
//! that points the client at `/.well-known/oauth-protected-resource`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use mandate_types::PlayerId;

/// Longest token accepted, before any parsing.
pub const MAX_TOKEN: usize = 4096;
/// Longest accepted lifetime (`exp - iat`), in seconds.
pub const MAX_LIFETIME: u64 = 15 * 60;
/// Clock skew allowed on `iat`, in seconds.
pub const SKEW: u64 = 60;
/// Scope a token needs to play.
pub const SCOPE: &str = "play";

/// What the verifier trusts.
#[derive(Clone)]
pub struct AuthConfig {
    /// This MCP resource, the required `aud`, like `https://mandateofearth.com/mcp`.
    pub resource: String,
    /// The authorization server, the required `iss`.
    pub issuer: String,
    /// Ed25519 public keys by `kid`.
    pub keys: HashMap<String, VerifyingKey>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    alg: String,
    typ: String,
    kid: String,
}

#[derive(serde::Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Aud,
    exp: u64,
    iat: u64,
    #[serde(default)]
    scope: String,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Aud {
    One(String),
    Many(Vec<String>),
}

fn b64(part: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(part).ok()
}

fn valid_sub(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl AuthConfig {
    /// Verify a bearer token at `now` (Unix seconds). Returns the player, or
    /// why the token was refused (for logs only; clients get `invalid_token`).
    pub fn verify(&self, token: &str, now: u64) -> Result<PlayerId, &'static str> {
        if token.len() > MAX_TOKEN {
            return Err("too long");
        }
        let mut parts = token.split('.');
        let (Some(h), Some(p), Some(s), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err("not a compact JWS");
        };
        let header: Header = b64(h)
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or("bad header")?;
        if header.alg != "EdDSA" || !header.typ.eq_ignore_ascii_case("at+jwt") {
            return Err("wrong alg or typ");
        }
        let key = self.keys.get(&header.kid).ok_or("unknown kid")?;
        let sig = b64(s)
            .and_then(|b| Signature::from_slice(&b).ok())
            .ok_or("bad signature encoding")?;
        let signed = &token[..h.len() + 1 + p.len()];
        key.verify_strict(signed.as_bytes(), &sig)
            .map_err(|_| "bad signature")?;
        let c: Claims = b64(p)
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or("bad claims")?;
        if c.iss != self.issuer {
            return Err("wrong issuer");
        }
        let aud_ok = match &c.aud {
            Aud::One(a) => *a == self.resource,
            Aud::Many(v) => v.contains(&self.resource),
        };
        if !aud_ok {
            return Err("wrong audience");
        }
        if c.exp <= now || c.iat > now + SKEW || c.exp.saturating_sub(c.iat) > MAX_LIFETIME {
            return Err("expired or bad lifetime");
        }
        if !c.scope.split(' ').any(|x| x == SCOPE) {
            return Err("missing scope");
        }
        if !valid_sub(&c.sub) {
            return Err("bad subject");
        }
        Ok(PlayerId::new(c.sub))
    }

    /// Parse a JWKS with Ed25519 (`OKP`) keys.
    pub fn keys_from_jwks(jwks: &str) -> Result<HashMap<String, VerifyingKey>, String> {
        #[derive(serde::Deserialize)]
        struct Jwk {
            kty: String,
            crv: String,
            kid: String,
            x: String,
        }
        #[derive(serde::Deserialize)]
        struct Jwks {
            keys: Vec<Jwk>,
        }
        let set: Jwks = serde_json::from_str(jwks).map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        for k in set
            .keys
            .into_iter()
            .filter(|k| k.kty == "OKP" && k.crv == "Ed25519")
        {
            let x: [u8; 32] = b64(&k.x).and_then(|b| b.try_into().ok()).ok_or("bad key")?;
            out.insert(
                k.kid,
                VerifyingKey::from_bytes(&x).map_err(|e| e.to_string())?,
            );
        }
        if out.is_empty() {
            return Err("no Ed25519 keys".into());
        }
        Ok(out)
    }

    /// RFC 9728 protected resource metadata.
    pub fn metadata(&self) -> serde_json::Value {
        serde_json::json!({
            "resource": self.resource,
            "authorization_servers": [self.issuer],
            "bearer_methods_supported": ["header"],
            "scopes_supported": [SCOPE],
            "resource_name": "Mandate of Earth",
            "resource_documentation": "https://mandateofearth.com/play-from-claude",
        })
    }

    fn metadata_url(&self) -> String {
        let origin = self.resource.trim_end_matches('/');
        let origin = origin.rsplit_once('/').map_or(origin, |(o, _)| o);
        format!("{origin}/.well-known/oauth-protected-resource")
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Axum middleware: verify the bearer token or answer 401.
pub async fn require_token(
    State(cfg): State<Arc<AuthConfig>>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    match token.map(|t| cfg.verify(t.trim(), now())) {
        Some(Ok(player)) => {
            req.extensions_mut().insert(player);
            next.run(req).await
        }
        refused => {
            let error = if refused.is_some() {
                r#", error="invalid_token""#
            } else {
                ""
            };
            let challenge = format!(
                r#"Bearer resource_metadata="{}", scope="{SCOPE}"{error}"#,
                cfg.metadata_url()
            );
            let mut res = StatusCode::UNAUTHORIZED.into_response();
            if let Ok(v) = HeaderValue::from_str(&challenge) {
                res.headers_mut().insert(header::WWW_AUTHENTICATE, v);
            }
            res
        }
    }
}
