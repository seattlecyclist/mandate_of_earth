//! [`PiiVault`] over HTTP, for api-gateway, social-gateway and mcp-gateway.
//! Talks to the pii-vault service (see [`crate::server`]) on the `pii` network.

use std::time::Duration;

use mandate_types::services::PiiVault;
use mandate_types::{Error, PlayerId, Result};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::tls::{addr_ok, Http, TlsFiles};

/// HTTP client for the pii-vault service.
pub struct HttpVault {
    base: String,
    token: Zeroizing<String>,
    http: Http,
}

impl HttpVault {
    /// `base` like `http://pii-vault:8080`; `token` is this caller's bearer token.
    /// Plain HTTP only to loopback or internal container names.
    pub fn new(base: &str, token: &str) -> Result<Self> {
        Self::with_tls(base, token, None)
    }

    /// As [`HttpVault::new`], but with mTLS: `base` must be `https://` and the
    /// service must present a certificate from the private CA.
    pub fn with_tls(base: &str, token: &str, tls: Option<&TlsFiles>) -> Result<Self> {
        let base = base.trim_end_matches('/').to_string();
        if !addr_ok(&base, tls.is_some()) {
            return Err(Error::Invalid(
                "pii-vault address must be internal, or https with mTLS".into(),
            ));
        }
        if token.len() < 32 {
            return Err(Error::Invalid("pii-vault token too short".into()));
        }
        let http = Http::new(Duration::from_secs(5), tls).map_err(Error::Invalid)?;
        Ok(Self {
            base,
            token: Zeroizing::new(token.to_string()),
            http,
        })
    }

    /// From `PII_VAULT_URL`, `PII_VAULT_TOKEN_FILE` and, when set, the `MOE_TLS_*` files.
    pub fn from_env() -> Result<Self> {
        let url = std::env::var("PII_VAULT_URL")
            .map_err(|_| Error::Internal("PII_VAULT_URL unset".into()))?;
        let path = std::env::var("PII_VAULT_TOKEN_FILE")
            .map_err(|_| Error::Internal("PII_VAULT_TOKEN_FILE unset".into()))?;
        let token = Zeroizing::new(
            std::fs::read_to_string(path)
                .map_err(|_| Error::Internal("PII_VAULT_TOKEN_FILE unreadable".into()))?,
        );
        let tls = TlsFiles::from_env().map_err(Error::Internal)?;
        Self::with_tls(&url, token.trim(), tls.as_ref())
    }

    fn call(&self, path: &str, body: Value) -> Result<Value> {
        let auth = Zeroizing::new(format!("Bearer {}", self.token.as_str()));
        let (code, v) = self
            .http
            .post(
                &format!("{}{path}", self.base),
                &[("Authorization", auth.as_str())],
                &body,
            )
            .map_err(|_| Error::Internal("vault unreachable".into()))?;
        if (200..300).contains(&code) {
            return Ok(v);
        }
        let msg = v["error"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| format!("status {code}"));
        Err(match code {
            400 => Error::Invalid(msg),
            401 | 403 => Error::Forbidden(msg),
            404 => Error::NotFound(msg),
            _ => Error::Internal("vault unavailable".into()),
        })
    }
}

fn opt_str(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().map(String::from)
}

impl PiiVault for HttpVault {
    fn store_email(&self, player: &PlayerId, email: &str) -> Result<String> {
        let v = self.call(
            "/v1/email/store",
            json!({ "player": player.0, "email": email }),
        )?;
        opt_str(&v, "index").ok_or(Error::Internal("vault reply".into()))
    }

    fn find_by_email(&self, email: &str) -> Result<Option<PlayerId>> {
        Ok(opt_str(
            &self.call("/v1/email/find", json!({ "email": email }))?,
            "player",
        )
        .map(PlayerId::new))
    }

    fn email_of(&self, player: &PlayerId) -> Result<Option<String>> {
        Ok(opt_str(
            &self.call("/v1/email/get", json!({ "player": player.0 }))?,
            "email",
        ))
    }

    fn store_social_token(&self, player: &PlayerId, platform: &str, token: &str) -> Result<()> {
        self.call(
            "/v1/social/store",
            json!({ "player": player.0, "platform": platform, "token": token }),
        )
        .map(|_| ())
    }

    fn social_token(&self, player: &PlayerId, platform: &str) -> Result<Option<String>> {
        let v = self.call(
            "/v1/social/get",
            json!({ "player": player.0, "platform": platform }),
        )?;
        Ok(opt_str(&v, "token"))
    }

    fn forget_player(&self, player: &PlayerId) -> Result<u64> {
        let v = self.call("/v1/forget", json!({ "player": player.0 }))?;
        v["deleted"]
            .as_u64()
            .ok_or(Error::Internal("vault reply".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{serve_on, Callers};
    use crate::{LocalKeyService, MemoryStore, Vault};

    const API: &str = "api-token-for-tests-only-0000000000";
    const SOCIAL: &str = "social-token-for-tests-only-000000000";

    /// Real server on a random loopback port.
    fn server() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let v = Vault::new(
                LocalKeyService::ephemeral().unwrap(),
                MemoryStore::default(),
            );
            let c = Callers::parse(&format!("api:{API}\nsocial:{SOCIAL}")).unwrap();
            serve_on(l, &v, &c, None).unwrap();
        });
        base
    }

    /// Real server over mTLS with a throwaway CA.
    fn tls_server(ca: &crate::tls::testpki::Ca) -> String {
        let cfg = ca.leaf("pii-vault").server_config().unwrap();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("https://localhost:{}", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let v = Vault::new(
                LocalKeyService::ephemeral().unwrap(),
                MemoryStore::default(),
            );
            let c = Callers::parse(&format!("api:{API}\nsocial:{SOCIAL}")).unwrap();
            serve_on(l, &v, &c, Some(cfg)).unwrap();
        });
        base
    }

    #[test]
    fn round_trip_over_mutual_tls() {
        let ca = crate::tls::testpki::Ca::new();
        let base = tls_server(&ca);
        let api = HttpVault::with_tls(&base, API, Some(&ca.leaf("api-gateway"))).unwrap();
        let p = PlayerId::new("p1");
        api.store_email(&p, "a@x.com").unwrap();
        assert_eq!(api.email_of(&p).unwrap().as_deref(), Some("a@x.com"));
        // A client whose cert comes from another CA cannot even connect.
        let intruder =
            HttpVault::with_tls(&base, API, Some(&crate::tls::testpki::Ca::new().leaf("x")))
                .unwrap();
        assert_eq!(
            intruder.email_of(&p),
            Err(Error::Internal("vault unreachable".into()))
        );
        // Plain HTTP to the TLS port fails too.
        assert!(
            HttpVault::with_tls(&base.replace("https", "http"), API, Some(&ca.leaf("y"))).is_err()
        );
    }

    #[test]
    fn full_round_trip_over_http() {
        let base = server();
        let api = HttpVault::new(&base, API).unwrap();
        let social = HttpVault::new(&base, SOCIAL).unwrap();
        let p = PlayerId::new("p1");
        assert_eq!(api.store_email(&p, "A@x.com").unwrap().len(), 64);
        assert_eq!(api.find_by_email("a@x.com").unwrap(), Some(p.clone()));
        assert_eq!(api.email_of(&p).unwrap().as_deref(), Some("a@x.com"));
        social.store_social_token(&p, "bluesky", "tok").unwrap();
        assert_eq!(
            social.social_token(&p, "bluesky").unwrap().as_deref(),
            Some("tok")
        );
        assert_eq!(api.forget_player(&p).unwrap(), 2);
        assert_eq!(api.email_of(&p).unwrap(), None);
    }

    #[test]
    fn errors_map_to_shared_types() {
        let base = server();
        let api = HttpVault::new(&base, API).unwrap();
        let social = HttpVault::new(&base, SOCIAL).unwrap();
        let wrong = HttpVault::new(&base, &"x".repeat(32)).unwrap();
        let p = PlayerId::new("p1");
        assert!(matches!(social.email_of(&p), Err(Error::Forbidden(_))));
        assert!(matches!(wrong.email_of(&p), Err(Error::Forbidden(_))));
        assert!(matches!(
            api.store_email(&p, "nope"),
            Err(Error::Invalid(_))
        ));
        api.store_email(&p, "a@x.com").unwrap();
        assert!(matches!(
            api.store_email(&PlayerId::new("p2"), "a@x.com"),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn refuses_external_addresses_and_short_tokens() {
        assert!(HttpVault::new("http://evil.example.com:8080", API).is_err());
        assert!(HttpVault::new("http://pii-vault:8080", "short").is_err());
        assert!(HttpVault::new("http://pii-vault:8080/", API).is_ok());
        let dead = HttpVault::new("http://127.0.0.1:9", API).unwrap();
        assert_eq!(
            dead.email_of(&PlayerId::new("p")),
            Err(Error::Internal("vault unreachable".into()))
        );
    }
}
