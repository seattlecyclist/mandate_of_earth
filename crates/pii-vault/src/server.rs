//! The pii-vault HTTP service, reachable only on the internal `pii` network.
//!
//! Every request must carry `Authorization: Bearer <token>` for a caller role.
//! Roles limit what each caller can touch: `api` (api-gateway) handles email
//! and account deletion, `social` (social-gateway) handles social tokens only.

use std::io::Read;

use mandate_types::services::PiiVault;
use mandate_types::{Error, PlayerId};
use serde::Deserialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

/// Largest request body accepted.
const MAX_BODY: usize = 4096;

/// What a caller may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// api-gateway: email store, lookup, decrypt, and forget.
    Api,
    /// social-gateway: social tokens only.
    Social,
}

/// Bearer tokens per role, loaded from a file of `role:token` lines.
pub struct Callers(Vec<(Role, Zeroizing<String>)>);

impl Callers {
    /// Parse `api:<token>` / `social:<token>` lines. Tokens must be 32+ chars.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut v = Vec::new();
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let (role, tok) = line.split_once(':').ok_or("expected role:token")?;
            let role = match role {
                "api" => Role::Api,
                "social" => Role::Social,
                _ => return Err("unknown role".into()),
            };
            if tok.len() < 32 {
                return Err("token too short".into());
            }
            v.push((role, Zeroizing::new(tok.to_string())));
        }
        if v.is_empty() {
            return Err("no callers".into());
        }
        Ok(Self(v))
    }

    fn role_for(&self, header: Option<&str>) -> Option<Role> {
        let presented = header?.strip_prefix("Bearer ")?.as_bytes();
        // Check every token in constant time so timing reveals nothing.
        let mut found = None;
        for (role, tok) in &self.0 {
            if ct_eq(presented, tok.as_bytes()) {
                found = Some(*role);
            }
        }
        found
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Req {
    player: Option<String>,
    email: Option<String>,
    platform: Option<String>,
    token: Option<String>,
}

fn player(r: &Req) -> Result<PlayerId, Error> {
    let p = r
        .player
        .as_deref()
        .ok_or(Error::Invalid("player required".into()))?;
    let ok = !p.is_empty()
        && p.len() <= 64
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| PlayerId::new(p))
        .ok_or(Error::Invalid("player id".into()))
}

fn need<'a>(v: &'a Option<String>, name: &str) -> Result<&'a str, Error> {
    v.as_deref()
        .ok_or(Error::Invalid(format!("{name} required")))
}

/// Handle one request: returns HTTP status and JSON body. Pure, for tests.
pub fn handle(
    vault: &dyn PiiVault,
    role: Option<Role>,
    method: &str,
    path: &str,
    body: &[u8],
) -> (u16, Value) {
    if method == "GET" && path == "/healthz" {
        return (200, json!({ "ok": true }));
    }
    let Some(role) = role else {
        return (401, json!({ "error": "unauthorized" }));
    };
    if method != "POST" {
        return (405, json!({ "error": "method" }));
    }
    let req: Req = match serde_json::from_slice(body) {
        Ok(r) => r,
        Err(_) => return (400, json!({ "error": "bad json" })),
    };
    let allowed = match path {
        "/v1/email/store" | "/v1/email/find" | "/v1/email/get" | "/v1/forget" => role == Role::Api,
        "/v1/social/store" | "/v1/social/get" => role == Role::Social,
        _ => return (404, json!({ "error": "not found" })),
    };
    if !allowed {
        return (403, json!({ "error": "forbidden" }));
    }
    let out = match path {
        "/v1/email/store" => player(&req)
            .and_then(|p| vault.store_email(&p, need(&req.email, "email")?))
            .map(|ix| json!({ "index": ix })),
        "/v1/email/find" => need(&req.email, "email")
            .and_then(|e| vault.find_by_email(e))
            .map(|p| json!({ "player": p.map(|p| p.0) })),
        "/v1/email/get" => player(&req)
            .and_then(|p| vault.email_of(&p))
            .map(|e| json!({ "email": e })),
        "/v1/social/store" => player(&req)
            .and_then(|p| {
                vault.store_social_token(
                    &p,
                    need(&req.platform, "platform")?,
                    need(&req.token, "token")?,
                )
            })
            .map(|_| json!({ "ok": true })),
        "/v1/social/get" => player(&req)
            .and_then(|p| vault.social_token(&p, need(&req.platform, "platform")?))
            .map(|t| json!({ "token": t })),
        _ => player(&req)
            .and_then(|p| vault.forget_player(&p))
            .map(|n| json!({ "deleted": n })),
    };
    match out {
        Ok(v) => (200, v),
        Err(Error::Invalid(m)) => (400, json!({ "error": m })),
        Err(_) => (503, json!({ "error": "vault unavailable" })),
    }
}

/// Serve forever on `addr`. Each request is handled on the server thread pool.
pub fn serve(addr: &str, vault: &(dyn PiiVault + Sync), callers: &Callers) -> std::io::Result<()> {
    serve_on(std::net::TcpListener::bind(addr)?, vault, callers)
}

/// Serve forever on an already-bound listener (tests bind port 0).
pub fn serve_on(
    listener: std::net::TcpListener,
    vault: &(dyn PiiVault + Sync),
    callers: &Callers,
) -> std::io::Result<()> {
    let server = tiny_http::Server::from_listener(listener, None).map_err(std::io::Error::other)?;
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| loop {
                let Ok(mut rq) = server.recv() else { break };
                let auth = rq
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("Authorization"))
                    .map(|h| h.value.as_str().to_string());
                let mut body = Vec::new();
                let too_big = rq.body_length().is_some_and(|n| n > MAX_BODY)
                    || rq
                        .as_reader()
                        .take(MAX_BODY as u64 + 1)
                        .read_to_end(&mut body)
                        .is_err()
                    || body.len() > MAX_BODY;
                let (code, v) = if too_big {
                    (413, json!({ "error": "too large" }))
                } else {
                    let role = callers.role_for(auth.as_deref());
                    handle(vault, role, rq.method().as_str(), rq.url(), &body)
                };
                let ct = tiny_http::Header::from_bytes("Content-Type", "application/json")
                    .expect("static header");
                let _ = rq.respond(
                    tiny_http::Response::from_string(v.to_string())
                        .with_status_code(code)
                        .with_header(ct),
                );
            });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LocalKeyService, MemoryStore, Vault};

    fn v() -> Vault<LocalKeyService, MemoryStore> {
        Vault::new(
            LocalKeyService::ephemeral().unwrap(),
            MemoryStore::default(),
        )
    }

    fn call(v: &dyn PiiVault, role: Option<Role>, path: &str, body: Value) -> (u16, Value) {
        handle(v, role, "POST", path, body.to_string().as_bytes())
    }

    #[test]
    fn api_role_runs_the_email_lifecycle() {
        let v = v();
        let api = Some(Role::Api);
        assert_eq!(
            call(
                &v,
                api,
                "/v1/email/store",
                json!({"player":"p1","email":"A@x.com"})
            )
            .0,
            200
        );
        assert_eq!(
            call(&v, api, "/v1/email/find", json!({"email":"a@x.com"})).1["player"],
            "p1"
        );
        assert_eq!(
            call(&v, api, "/v1/email/get", json!({"player":"p1"})).1["email"],
            "a@x.com"
        );
        assert_eq!(
            call(&v, api, "/v1/forget", json!({"player":"p1"})).1["deleted"],
            1
        );
        assert_eq!(
            call(&v, api, "/v1/email/get", json!({"player":"p1"})).1["email"],
            Value::Null
        );
    }

    #[test]
    fn roles_are_enforced() {
        let v = v();
        assert_eq!(
            call(&v, None, "/v1/email/get", json!({"player":"p1"})).0,
            401
        );
        assert_eq!(
            call(
                &v,
                Some(Role::Social),
                "/v1/email/get",
                json!({"player":"p1"})
            )
            .0,
            403
        );
        assert_eq!(
            call(
                &v,
                Some(Role::Api),
                "/v1/social/get",
                json!({"player":"p1","platform":"x"})
            )
            .0,
            403
        );
        let s = Some(Role::Social);
        assert_eq!(
            call(
                &v,
                s,
                "/v1/social/store",
                json!({"player":"p1","platform":"bluesky","token":"t"})
            )
            .0,
            200
        );
        assert_eq!(
            call(
                &v,
                s,
                "/v1/social/get",
                json!({"player":"p1","platform":"bluesky"})
            )
            .1["token"],
            "t"
        );
    }

    #[test]
    fn bad_input_is_rejected() {
        let v = v();
        let api = Some(Role::Api);
        assert_eq!(handle(&v, api, "POST", "/v1/email/get", b"{").0, 400);
        assert_eq!(
            call(&v, api, "/v1/email/get", json!({"player":"../x"})).0,
            400
        );
        assert_eq!(
            call(&v, api, "/v1/email/get", json!({"player":"p","extra":1})).0,
            400
        );
        assert_eq!(call(&v, api, "/v1/nope", json!({})).0, 404);
        assert_eq!(handle(&v, api, "GET", "/v1/email/get", b"").0, 405);
        assert_eq!(handle(&v, None, "GET", "/healthz", b"").0, 200);
    }

    #[test]
    fn caller_tokens_parse_and_match() {
        let t = "a".repeat(32);
        let c =
            Callers::parse(&format!("# comment\napi:{t}\nsocial:{}\n", "b".repeat(40))).unwrap();
        assert_eq!(c.role_for(Some(&format!("Bearer {t}"))), Some(Role::Api));
        assert_eq!(
            c.role_for(Some(&format!("Bearer {}", "b".repeat(40)))),
            Some(Role::Social)
        );
        assert_eq!(c.role_for(Some("Bearer wrong")), None);
        assert_eq!(c.role_for(None), None);
        assert!(Callers::parse("api:short").is_err());
        assert!(Callers::parse("root:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").is_err());
        assert!(Callers::parse("").is_err());
    }
}
