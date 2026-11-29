//! [`KeyService`] backed by OpenBao's transit secrets engine.
//!
//! The key-encrypting key (`datakey` / `decrypt`) and the blind-index key
//! (`hmac`) are two separate transit keys. The token only needs the policy in
//! `deploy/openbao/pii-vault.hcl`, which cannot read or export either key.

use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::tls::{addr_ok, Http, TlsFiles};
use crate::{BlindIndex, DataKey, KeyService, VaultError, WrappedKey};

/// Connection settings. Load the token from the server environment or a file
/// outside the repo, never from git.
pub struct OpenBaoConfig {
    /// Base URL: loopback or a single-label container name on the internal
    /// `pii` network, such as `http://openbao:8200`. TLS (mTLS with a private
    /// CA) is not built in yet, so any other address is refused.
    pub addr: String,
    /// Transit mount path, normally `transit`.
    pub mount: String,
    /// Transit key that wraps data keys.
    pub kek_key: String,
    /// Transit key for blind indexes. Never rotate it without reindexing.
    pub hmac_key: String,
    /// HMAC key version to pin, so lookups stay stable across rotations.
    pub hmac_key_version: u32,
    /// OpenBao token for the `pii-vault` policy.
    pub token: Zeroizing<String>,
    /// Per-request timeout.
    pub timeout: Duration,
    /// mTLS material; `None` means plain HTTP on the internal network.
    pub tls: Option<TlsFiles>,
}

impl OpenBaoConfig {
    /// Read settings from `OPENBAO_ADDR` and `OPENBAO_TOKEN` (or `OPENBAO_TOKEN_FILE`),
    /// with the default mount and key names.
    pub fn from_env() -> Result<Self, VaultError> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let addr =
            var("OPENBAO_ADDR").ok_or(VaultError::KeyService("OPENBAO_ADDR unset".into()))?;
        let token = match (var("OPENBAO_TOKEN"), var("OPENBAO_TOKEN_FILE")) {
            (Some(t), _) => t,
            (None, Some(path)) => std::fs::read_to_string(path)
                .map_err(|_| VaultError::KeyService("OPENBAO_TOKEN_FILE unreadable".into()))?
                .trim()
                .to_string(),
            _ => return Err(VaultError::KeyService("OPENBAO_TOKEN unset".into())),
        };
        let mut cfg = Self::new(addr, token);
        cfg.tls = TlsFiles::from_env().map_err(VaultError::KeyService)?;
        Ok(cfg)
    }

    /// Settings with default mount (`transit`) and key names
    /// (`pii-kek`, `pii-blind-index` version 1) and a 5 s timeout.
    pub fn new(addr: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            addr: addr.into().trim_end_matches('/').to_string(),
            mount: "transit".into(),
            kek_key: "pii-kek".into(),
            hmac_key: "pii-blind-index".into(),
            hmac_key_version: 1,
            token: Zeroizing::new(token.into()),
            timeout: Duration::from_secs(5),
            tls: None,
        }
    }
}

/// OpenBao transit client.
pub struct OpenBaoKeyService {
    cfg: OpenBaoConfig,
    http: Http,
}

impl OpenBaoKeyService {
    /// Build a client. With `cfg.tls` set the address must be `https://` and
    /// OpenBao must present a certificate from the private CA; without it, only
    /// plain HTTP to loopback or an internal container name is accepted.
    pub fn new(cfg: OpenBaoConfig) -> Result<Self, VaultError> {
        if !addr_ok(&cfg.addr, cfg.tls.is_some()) {
            return Err(VaultError::KeyService(
                "OpenBao address must be internal, or https with mTLS".into(),
            ));
        }
        for name in [&cfg.mount, &cfg.kek_key, &cfg.hmac_key] {
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(VaultError::KeyService("bad mount or key name".into()));
            }
        }
        let http = Http::new(cfg.timeout, cfg.tls.as_ref()).map_err(VaultError::KeyService)?;
        Ok(Self { cfg, http })
    }

    /// Renew this service's periodic token. Call it daily; the token lapses
    /// after its period (32 days) without renewal.
    pub fn renew_token(&self) -> Result<(), VaultError> {
        self.post("auth/token/renew-self", json!({})).map(|_| ())
    }

    fn call(&self, path: &str, body: Value) -> Result<Value, VaultError> {
        self.post(&format!("{}/{path}", self.cfg.mount), body)
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, VaultError> {
        let url = format!("{}/v1/{path}", self.cfg.addr);
        // Errors name the status only; never the token or payload.
        let (code, mut v) = self
            .http
            .post(&url, &[("X-Vault-Token", self.cfg.token.as_str())], &body)
            .map_err(|_| VaultError::KeyService("unreachable".into()))?;
        if !(200..300).contains(&code) {
            return Err(VaultError::KeyService(format!("status {code}")));
        }
        Ok(v.get_mut("data").map(Value::take).unwrap_or(Value::Null))
    }
}

/// `http://host:port` where host is loopback or one label with no dots.
pub(crate) fn plain_http_ok(addr: &str) -> bool {
    let Some(rest) = addr.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
        || (!host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

fn field<'a>(data: &'a Value, name: &str) -> Result<&'a str, VaultError> {
    data.get(name)
        .and_then(Value::as_str)
        .ok_or(VaultError::KeyService(format!("missing {name}")))
}

fn key_from_b64(s: &str) -> Result<DataKey, VaultError> {
    let raw = Zeroizing::new(B64.decode(s).map_err(|_| VaultError::Decrypt)?);
    let bytes: [u8; 32] = raw.as_slice().try_into().map_err(|_| VaultError::Decrypt)?;
    Ok(DataKey::from_bytes(bytes))
}

impl KeyService for OpenBaoKeyService {
    fn generate_data_key(&self) -> Result<(DataKey, WrappedKey), VaultError> {
        let data = self.call(
            &format!("datakey/plaintext/{}", self.cfg.kek_key),
            json!({ "bits": 256 }),
        )?;
        let plaintext = Zeroizing::new(field(&data, "plaintext")?.to_string());
        let wrapped = field(&data, "ciphertext")?;
        if !wrapped.starts_with("vault:v") {
            return Err(VaultError::KeyService("unexpected ciphertext".into()));
        }
        Ok((key_from_b64(&plaintext)?, WrappedKey(wrapped.to_string())))
    }

    fn unwrap_data_key(&self, wrapped: &WrappedKey) -> Result<DataKey, VaultError> {
        let data = self.call(
            &format!("decrypt/{}", self.cfg.kek_key),
            json!({ "ciphertext": wrapped.0 }),
        )?;
        key_from_b64(&Zeroizing::new(field(&data, "plaintext")?.to_string()))
    }

    fn rewrap_data_key(&self, wrapped: &WrappedKey) -> Result<WrappedKey, VaultError> {
        let data = self.call(
            &format!("rewrap/{}", self.cfg.kek_key),
            json!({ "ciphertext": wrapped.0 }),
        )?;
        let w = field(&data, "ciphertext")?;
        if !w.starts_with("vault:v") {
            return Err(VaultError::KeyService("unexpected ciphertext".into()));
        }
        Ok(WrappedKey(w.to_string()))
    }

    fn blind_index(&self, input: &[u8]) -> Result<BlindIndex, VaultError> {
        let data = self.call(
            &format!("hmac/{}/sha2-256", self.cfg.hmac_key),
            json!({ "input": B64.encode(input), "key_version": self.cfg.hmac_key_version }),
        )?;
        // Format: vault:v<version>:<base64 mac>
        let mac = field(&data, "hmac")?
            .strip_prefix(&format!("vault:v{}:", self.cfg.hmac_key_version))
            .ok_or(VaultError::KeyService("hmac version mismatch".into()))?;
        let raw = B64
            .decode(mac)
            .map_err(|_| VaultError::KeyService("hmac encoding".into()))?;
        Ok(BlindIndex(raw.try_into().map_err(|_| {
            VaultError::KeyService("hmac length".into())
        })?))
    }
}

#[cfg(test)]
mod tests;
