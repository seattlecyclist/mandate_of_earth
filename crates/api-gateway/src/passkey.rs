//! Passkeys (WebAuthn), minimal and strict: ES256 only, no attestation, user verification required.
//! Hand-rolled on RustCrypto because `webauthn-rs` is MPL-licensed and needs OpenSSL, both banned by `deny.toml`.

use crate::persist::Op;
use crate::{authed, json_body, limited, start_session, ApiError};
use crate::{AppState, BAD_REQUEST, UNAUTHORIZED};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::{Extension, Json};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ciborium::Value;
use mandate_types::PlayerId;
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

const CHALLENGE_TTL: u64 = 300;
const MAX_PER_PLAYER: usize = 10;
const CAP: usize = 100_000;
/// Live challenges one client prefix (IPv4 address or IPv6 /64) may hold.
const MAX_CHALLENGES_PER_PREFIX: usize = 20;

struct Cred {
    player: PlayerId,
    key: VerifyingKey,
    sign_count: u32,
}

#[derive(Default)]
struct Inner {
    creds: HashMap<Vec<u8>, Cred>,
    // challenge -> (expiry, player when registering, client prefix)
    challenges: HashMap<String, (u64, Option<PlayerId>, IpAddr)>,
    per_prefix: HashMap<IpAddr, usize>,
}

impl Inner {
    fn keep_challenges(&mut self, keep: impl Fn(u64) -> bool) {
        self.challenges.retain(|_, (exp, _, _)| keep(*exp));
        self.per_prefix.clear();
        for (_, _, ip) in self.challenges.values() {
            *self.per_prefix.entry(*ip).or_insert(0) += 1;
        }
    }
}

/// Credential and challenge store (in memory; Postgres later).
#[derive(Default)]
pub struct Passkeys(Mutex<Inner>);

impl Passkeys {
    /// Put back a credential read from the database at startup; `false` if its stored key is unusable.
    pub(crate) fn restore(&self, id: Vec<u8>, player: String, key: &[u8], sign_count: u32) -> bool {
        let Ok(key) = VerifyingKey::from_sec1_bytes(key) else {
            return false;
        };
        self.lock().creds.insert(
            id,
            Cred {
                player: PlayerId::new(player),
                key,
                sign_count,
            },
        );
        true
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// `None` when this client prefix already holds its share. A full table evicts the oldest tenth instead of refusing everyone.
    fn new_challenge(&self, ip: IpAddr, player: Option<PlayerId>, now: u64) -> Option<String> {
        let mut g = self.lock();
        if g.challenges.len() >= CAP {
            g.keep_challenges(|exp| exp > now);
            if g.challenges.len() >= CAP {
                // Still full of live challenges: drop exactly the oldest tenth (ties broken arbitrarily).
                let mut by_age: Vec<(u64, String)> =
                    g.challenges.iter().map(|(k, v)| (v.0, k.clone())).collect();
                by_age.sort_unstable();
                for (_, k) in by_age.into_iter().take(CAP / 10) {
                    g.challenges.remove(&k);
                }
                g.keep_challenges(|_| true);
            }
        }
        if g.per_prefix.get(&ip).copied().unwrap_or(0) >= MAX_CHALLENGES_PER_PREFIX {
            g.keep_challenges(|exp| exp > now);
            if g.per_prefix.get(&ip).copied().unwrap_or(0) >= MAX_CHALLENGES_PER_PREFIX {
                return None;
            }
        }
        let c = crate::store::random_secret();
        g.challenges
            .insert(c.clone(), (now + CHALLENGE_TTL, player, ip));
        *g.per_prefix.entry(ip).or_insert(0) += 1;
        Some(c)
    }
    /// Single use: the challenge is gone whether or not it was still valid.
    fn take_challenge(&self, c: &str, now: u64) -> Option<Option<PlayerId>> {
        let mut g = self.lock();
        let (exp, p, ip) = g.challenges.remove(c)?;
        if let Some(n) = g.per_prefix.get_mut(&ip) {
            *n = n.saturating_sub(1);
        }
        (exp > now).then_some(p)
    }
}

fn bad<T>(_: T) -> ApiError {
    BAD_REQUEST
}

#[derive(Deserialize)]
struct ClientData {
    r#type: String,
    challenge: String,
    origin: String,
}

/// Check type, challenge (single use) and origin of `clientDataJSON`; returns the challenge's owner.
fn check_client_data(st: &AppState, raw: &[u8], ty: &str) -> Result<Option<PlayerId>, ApiError> {
    let cd: ClientData = serde_json::from_slice(raw).map_err(bad)?;
    if cd.r#type != ty || !st.cfg.allowed_origins.contains(&cd.origin) {
        return Err(UNAUTHORIZED);
    }
    st.passkeys
        .take_challenge(&cd.challenge, st.now())
        .ok_or(UNAUTHORIZED)
}

/// Check rpIdHash and the user-present and user-verified flags; returns (flags, sign count).
fn check_auth_data(st: &AppState, ad: &[u8]) -> Result<(u8, u32), ApiError> {
    if ad.len() < 37 || ad[..32] != Sha256::digest(st.cfg.rp_id.as_bytes())[..] {
        return Err(UNAUTHORIZED);
    }
    if ad[32] & 0x05 != 0x05 {
        return Err(UNAUTHORIZED);
    }
    Ok((ad[32], u32::from_be_bytes([ad[33], ad[34], ad[35], ad[36]])))
}

fn field(raw: &str, max: usize) -> Result<Vec<u8>, ApiError> {
    if raw.len() > max {
        return Err(BAD_REQUEST);
    }
    B64.decode(raw).map_err(bad)
}

/// Pull the ES256 key and credential id out of `authData`'s attested credential data.
fn parse_credential(ad: &[u8]) -> Option<(Vec<u8>, VerifyingKey)> {
    let rest = ad.get(37..)?;
    let len = u16::from_be_bytes([*rest.get(16)?, *rest.get(17)?]) as usize;
    let id = rest.get(18..18 + len)?.to_vec();
    let cose: Value = ciborium::from_reader(rest.get(18 + len..)?).ok()?;
    let map = cose.into_map().ok()?;
    let get = |k: i64| {
        map.iter()
            .find(|(a, _)| a.as_integer().is_some_and(|i| i128::from(i) == k as i128))
            .map(|(_, v)| v.clone())
    };
    let int = |v: Option<Value>| v.and_then(|v| v.as_integer()).map(i128::from);
    if int(get(1)) != Some(2) || int(get(3)) != Some(-7) || int(get(-1)) != Some(1) {
        return None;
    }
    let (x, y) = (get(-2)?.into_bytes().ok()?, get(-3)?.into_bytes().ok()?);
    if x.len() != 32 || y.len() != 32 {
        return None;
    }
    let sec1 = [&[4u8][..], &x, &y].concat();
    Some((id, VerifyingKey::from_sec1_bytes(&sec1).ok()?))
}

/// Start registering a passkey for the signed-in player.
pub async fn register_begin(
    State(st): State<Arc<AppState>>,
    Extension(crate::ClientIp(ip)): Extension<crate::ClientIp>,
    h: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (_, player) = authed(&st, &h)?;
    limited(&st, format!("pk-begin-ip:{ip}"), 30, 900)?;
    let challenge = st
        .passkeys
        .new_challenge(ip, Some(player.clone()), st.now())
        .ok_or(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            Some(60),
        ))?;
    Ok(Json(json!({
        "challenge": challenge,
        "rp": { "id": st.cfg.rp_id, "name": "Mandate of Earth" },
        "user": { "id": B64.encode(player.0.as_bytes()), "name": player.0, "displayName": player.0 },
        "pubKeyCredParams": [{ "type": "public-key", "alg": -7 }],
        "authenticatorSelection": { "residentKey": "required", "userVerification": "required" },
        "attestation": "none",
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterBody {
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    #[serde(rename = "attestationObject")]
    attestation_object: String,
}

/// Finish registration: verify the ceremony and store the credential.
pub async fn register_finish(
    State(st): State<Arc<AppState>>,
    Extension(crate::ClientIp(ip)): Extension<crate::ClientIp>,
    h: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let (_, player) = authed(&st, &h)?;
    limited(&st, format!("pk-finish-ip:{ip}"), 20, 900)?;
    let b: RegisterBody = json_body(&h, &body)?;
    let owner = check_client_data(&st, &field(&b.client_data_json, 1024)?, "webauthn.create")?;
    if owner.as_ref() != Some(&player) {
        return Err(UNAUTHORIZED);
    }
    let att: Value =
        ciborium::from_reader(&field(&b.attestation_object, 2048)?[..]).map_err(bad)?;
    let auth_data = att
        .into_map()
        .ok()
        .and_then(|m| m.into_iter().find(|(k, _)| k.as_text() == Some("authData")))
        .and_then(|(_, v)| v.into_bytes().ok())
        .ok_or(BAD_REQUEST)?;
    let (flags, count) = check_auth_data(&st, &auth_data)?;
    if flags & 0x40 == 0 {
        return Err(BAD_REQUEST);
    }
    let (id, key) = parse_credential(&auth_data).ok_or(BAD_REQUEST)?;
    let mut g = st.passkeys.lock();
    if g.creds.contains_key(&id)
        || g.creds.len() >= CAP
        || g.creds.values().filter(|c| c.player == player).count() >= MAX_PER_PLAYER
    {
        return Err(ApiError(StatusCode::CONFLICT, "conflict", None));
    }
    st.persist(Op::PutCred(
        id.clone(),
        player.0.clone(),
        key.to_sec1_point(false).as_bytes().to_vec(),
        count,
    ));
    g.creds.insert(
        id,
        Cred {
            player,
            key,
            sign_count: count,
        },
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Start a passkey sign-in (discoverable credentials, so no email is asked for).
pub async fn login_begin(
    State(st): State<Arc<AppState>>,
    Extension(crate::ClientIp(ip)): Extension<crate::ClientIp>,
) -> Result<Json<serde_json::Value>, ApiError> {
    limited(&st, format!("pk-begin-ip:{ip}"), 30, 900)?;
    let challenge = st
        .passkeys
        .new_challenge(ip, None, st.now())
        .ok_or(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            Some(60),
        ))?;
    Ok(Json(
        json!({ "challenge": challenge, "rpId": st.cfg.rp_id, "userVerification": "required" }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginBody {
    id: String,
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    #[serde(rename = "authenticatorData")]
    authenticator_data: String,
    signature: String,
}

/// Finish sign-in: verify the assertion, enforce the signature counter, open a session.
pub async fn login_finish(
    State(st): State<Arc<AppState>>,
    Extension(crate::ClientIp(ip)): Extension<crate::ClientIp>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    limited(&st, format!("pk-finish-ip:{ip}"), 20, 900)?;
    let b: LoginBody = json_body(&h, &body)?;
    let raw_cd = field(&b.client_data_json, 1024)?;
    check_client_data(&st, &raw_cd, "webauthn.get")?;
    let auth_data = field(&b.authenticator_data, 1024)?;
    let (_, count) = check_auth_data(&st, &auth_data)?;
    let sig = Signature::from_der(&field(&b.signature, 256)?).map_err(bad)?;
    let signed = [&auth_data[..], &Sha256::digest(&raw_cd)[..]].concat();
    let player = {
        let mut g = st.passkeys.lock();
        let id = field(&b.id, 1024)?;
        let cred = g.creds.get_mut(&id).ok_or(UNAUTHORIZED)?;
        cred.key.verify(&signed, &sig).map_err(|_| UNAUTHORIZED)?;
        if (count > 0 || cred.sign_count > 0) && count <= cred.sign_count {
            return Err(UNAUTHORIZED); // cloned authenticator or replay
        }
        cred.sign_count = count;
        st.persist(Op::SetCount(id, count));
        cred.player.clone()
    };
    start_session(&st, &player)
}
