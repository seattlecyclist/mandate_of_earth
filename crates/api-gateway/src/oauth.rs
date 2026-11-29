//! OAuth 2.1 authorization server for the MCP connector: metadata, key set, stateless dynamic client
//! registration and RFC 9068 access tokens. The mcp-gateway is only the resource server and verifies tokens
//! against `/.well-known/jwks.json`.
//!
//! Client ids are signed, not stored: `client_id = base64url(json) "." base64url(signature)`. Registration can then
//! never fill a table, and an id cannot be forged or its redirect URIs changed.

use crate::{json_body, limited, ApiError, AppState, ClientIp};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use mandate_types::PlayerId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Access tokens live at most this long, in seconds.
pub const ACCESS_TTL: u64 = 900;
const CLIENT_CONTEXT: &[u8] = b"moe-oauth-client-v1\0";
const MAX_REDIRECTS: usize = 5;

/// A registered (signed) client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    /// Display name shown on the consent screen.
    pub n: String,
    /// Exact redirect URIs the client may use.
    pub r: Vec<String>,
}

/// Signing key, issuer and audience of this authorization server.
pub struct OAuth {
    key: SigningKey,
    kid: String,
    issuer: String,
    audience: String,
}

impl OAuth {
    /// `seed` is the 32-byte Ed25519 private key; `issuer` like `https://mandateofearth.com`.
    pub fn new(seed: [u8; 32], issuer: &str, audience: &str) -> Self {
        let key = SigningKey::from_bytes(&seed);
        let kid = B64.encode(&Sha256::digest(key.verifying_key().as_bytes())[..8]);
        Self {
            key,
            kid,
            issuer: issuer.trim_end_matches('/').into(),
            audience: audience.into(),
        }
    }

    /// Read the seed from a file holding it as base64url (what deploy writes from OpenBao).
    pub fn from_seed_text(text: &str, issuer: &str, audience: &str) -> Result<Self, String> {
        let bytes = B64
            .decode(text.trim())
            .map_err(|_| "signing key is not base64url")?;
        let seed: [u8; 32] = bytes
            .try_into()
            .map_err(|_| "signing key must be 32 bytes")?;
        Ok(Self::new(seed, issuer, audience))
    }

    /// RFC 7517 key set with the one public key.
    pub fn jwks(&self) -> Value {
        json!({ "keys": [{ "kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "use": "sig", "kid": self.kid,
            "x": B64.encode(self.key.verifying_key().as_bytes()) }] })
    }

    /// RFC 8414 server metadata.
    pub fn metadata(&self) -> Value {
        let i = &self.issuer;
        json!({
            "issuer": i,
            "authorization_endpoint": format!("{i}/oauth/authorize"),
            "token_endpoint": format!("{i}/oauth/token"),
            "registration_endpoint": format!("{i}/oauth/register"),
            "jwks_uri": format!("{i}/.well-known/jwks.json"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "scopes_supported": ["play"],
        })
    }

    /// Mint an RFC 9068 access token for `player`.
    pub fn mint_access_token(
        &self,
        player: &PlayerId,
        client_id: &str,
        scope: &str,
        now: u64,
    ) -> String {
        let header = json!({ "alg": "EdDSA", "typ": "at+jwt", "kid": self.kid });
        let claims = json!({ "iss": self.issuer, "sub": player.0, "aud": self.audience, "client_id": client_id,
            "scope": scope, "iat": now, "exp": now + ACCESS_TTL, "jti": crate::store::random_secret()[..22] });
        let signing_input = format!(
            "{}.{}",
            B64.encode(header.to_string()),
            B64.encode(claims.to_string())
        );
        let sig = self.key.sign(signing_input.as_bytes());
        format!("{signing_input}.{}", B64.encode(sig.to_bytes()))
    }

    /// Check a token's signature, type, audience and expiry; returns its claims.
    pub fn verify_access_token(&self, token: &str, now: u64) -> Option<Value> {
        let (input, sig) = token.rsplit_once('.')?;
        let sig = Signature::from_slice(&B64.decode(sig).ok()?).ok()?;
        self.key
            .verifying_key()
            .verify(input.as_bytes(), &sig)
            .ok()?;
        let (h, c) = input.split_once('.')?;
        let header: Value = serde_json::from_slice(&B64.decode(h).ok()?).ok()?;
        let claims: Value = serde_json::from_slice(&B64.decode(c).ok()?).ok()?;
        let ok = header["typ"] == "at+jwt"
            && header["alg"] == "EdDSA"
            && claims["iss"] == self.issuer
            && claims["aud"] == self.audience
            && claims["exp"].as_u64()? > now;
        ok.then_some(claims)
    }

    /// Sign `v` under a context label into `base64url(json).base64url(signature)`.
    pub(crate) fn seal<T: Serialize>(&self, ctx: &[u8], v: &T) -> String {
        let payload = B64.encode(serde_json::to_vec(v).unwrap_or_default());
        let sig = self.key.sign(&[ctx, payload.as_bytes()].concat());
        format!("{payload}.{}", B64.encode(sig.to_bytes()))
    }

    /// Inverse of [`seal`](Self::seal); `None` unless this server signed it under the same context.
    pub(crate) fn open<T: serde::de::DeserializeOwned>(&self, ctx: &[u8], s: &str) -> Option<T> {
        let (payload, sig) = s.split_once('.')?;
        let sig = Signature::from_slice(&B64.decode(sig).ok()?).ok()?;
        let vk: VerifyingKey = self.key.verifying_key();
        vk.verify(&[ctx, payload.as_bytes()].concat(), &sig).ok()?;
        serde_json::from_slice(&B64.decode(payload).ok()?).ok()
    }

    /// Sign a client record into an opaque client id.
    pub fn issue_client_id(&self, c: &Client) -> String {
        self.seal(CLIENT_CONTEXT, c)
    }

    /// Recover a client from its id, or `None` if it was not issued by this server.
    pub fn verify_client_id(&self, id: &str) -> Option<Client> {
        self.open(CLIENT_CONTEXT, id)
    }

    pub(crate) fn issuer(&self) -> &str {
        &self.issuer
    }

    pub(crate) fn audience(&self) -> &str {
        &self.audience
    }
}

/// HTTPS, or plain HTTP only to a loopback host (native apps); no fragment, no credentials.
fn redirect_uri_ok(u: &str) -> bool {
    if u.len() > 300 || u.contains('#') || u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some((scheme, rest)) = u.split_once("://") else {
        return false;
    };
    let host_port = rest.split(['/', '?']).next().unwrap_or("");
    if host_port.is_empty() || host_port.contains('@') {
        return false;
    }
    let host = host_port.rsplit_once(':').map_or(host_port, |(h, p)| {
        if p.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            host_port
        }
    });
    match scheme {
        "https" => true,
        "http" => matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
        _ => false,
    }
}

pub(crate) fn oauth(st: &AppState) -> Result<&Arc<OAuth>, ApiError> {
    st.oauth
        .as_ref()
        .ok_or(ApiError(StatusCode::NOT_FOUND, "not_found", None))
}

/// `GET /.well-known/oauth-authorization-server`.
pub(crate) async fn metadata(State(st): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    Ok(Json(oauth(&st)?.metadata()))
}

/// `GET /.well-known/jwks.json`.
pub(crate) async fn jwks(State(st): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    Ok(Json(oauth(&st)?.jwks()))
}

#[derive(Deserialize)]
struct Registration {
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
}

/// `POST /oauth/register`: RFC 7591 dynamic client registration for public clients (PKCE, no secret).
pub(crate) async fn register(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    h: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let o = oauth(&st)?;
    limited(&st, format!("oauth-register-ip:{ip}"), 20, 3600)?;
    let r: Registration = json_body(&h, &body)?;
    let name = r.client_name.unwrap_or_default();
    let valid = !r.redirect_uris.is_empty()
        && r.redirect_uris.len() <= MAX_REDIRECTS
        && r.redirect_uris.iter().all(|u| redirect_uri_ok(u))
        && name.chars().count() <= 60
        && !name.chars().any(char::is_control)
        && r.token_endpoint_auth_method.as_deref().unwrap_or("none") == "none";
    if !valid {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
            None,
        ));
    }
    let client = Client {
        n: if name.is_empty() {
            "MCP client".into()
        } else {
            name
        },
        r: r.redirect_uris,
    };
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "client_id": o.issue_client_id(&client),
            "client_name": client.n,
            "redirect_uris": client.r,
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        })),
    ))
}
