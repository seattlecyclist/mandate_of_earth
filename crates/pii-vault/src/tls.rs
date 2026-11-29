//! Mutual TLS between internal services, with a private CA (never public web
//! roots). Every service gets a CA certificate plus its own certificate and key
//! from files named by `MOE_TLS_CA_FILE`, `MOE_TLS_CERT_FILE`, `MOE_TLS_KEY_FILE`.

use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::Value;
use ureq::tls::{Certificate, ClientCert, PrivateKey, RootCerts, TlsConfig, TlsProvider};

/// PEM material for one service: the private CA, its own chain and key.
#[derive(Clone)]
pub struct TlsFiles {
    /// CA certificate(s) PEM.
    pub ca: Vec<u8>,
    /// This service's certificate chain PEM.
    pub cert: Vec<u8>,
    /// This service's private key PEM.
    pub key: Vec<u8>,
}

impl std::fmt::Debug for TlsFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TlsFiles(<redacted>)")
    }
}

impl TlsFiles {
    /// Read the three files from env, or `None` when `MOE_TLS_CA_FILE` is unset.
    pub fn from_env() -> Result<Option<Self>, String> {
        let Ok(ca) = std::env::var("MOE_TLS_CA_FILE") else {
            return Ok(None);
        };
        let read = |var: &str| {
            let path = std::env::var(var).map_err(|_| format!("{var} unset"))?;
            std::fs::read(path).map_err(|_| format!("{var} unreadable"))
        };
        Ok(Some(Self {
            ca: std::fs::read(ca).map_err(|_| "MOE_TLS_CA_FILE unreadable".to_string())?,
            cert: read("MOE_TLS_CERT_FILE")?,
            key: read("MOE_TLS_KEY_FILE")?,
        }))
    }

    fn certs(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, String> {
        let v: Vec<_> = CertificateDer::pem_slice_iter(pem)
            .collect::<Result<_, _>>()
            .map_err(|_| "bad certificate PEM".to_string())?;
        if v.is_empty() {
            return Err("no certificate in PEM".into());
        }
        Ok(v)
    }

    /// rustls server config that requires a client certificate from the CA.
    pub fn server_config(&self) -> Result<Arc<rustls::ServerConfig>, String> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut roots = rustls::RootCertStore::empty();
        for c in Self::certs(&self.ca)? {
            roots.add(c).map_err(|_| "bad CA certificate".to_string())?;
        }
        let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
            Arc::new(roots),
            provider.clone(),
        )
        .build()
        .map_err(|e| format!("client verifier: {e}"))?;
        let key =
            PrivateKeyDer::from_pem_slice(&self.key).map_err(|_| "bad key PEM".to_string())?;
        let cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| e.to_string())?
            .with_client_cert_verifier(verifier)
            .with_single_cert(Self::certs(&self.cert)?, key)
            .map_err(|e| format!("server cert: {e}"))?;
        Ok(Arc::new(cfg))
    }

    fn client_tls(&self) -> Result<TlsConfig, String> {
        let ca = Self::certs(&self.ca)?
            .into_iter()
            .map(|c| Certificate::from_der(c.as_ref()).to_owned())
            .collect();
        let chain: Vec<_> = Self::certs(&self.cert)?
            .into_iter()
            .map(|c| Certificate::from_der(c.as_ref()).to_owned())
            .collect();
        let key = PrivateKey::from_pem(&self.key)
            .map_err(|_| "bad key PEM".to_string())?
            .to_owned();
        Ok(TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .root_certs(RootCerts::Specific(Arc::new(ca)))
            .client_cert(Some(ClientCert::new_with_certs(&chain, key)))
            .build())
    }
}

/// Small JSON-over-HTTP(S) client shared by the OpenBao and pii-vault clients.
pub(crate) struct Http {
    agent: ureq::Agent,
}

/// Why a call failed before any HTTP status was received.
pub(crate) struct Unreachable;

impl Http {
    /// With `tls`, only `https://` URLs are allowed (checked by the caller) and
    /// the peer must present a certificate from the private CA.
    pub(crate) fn new(timeout: Duration, tls: Option<&TlsFiles>) -> Result<Self, String> {
        let mut b = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(0)
            .http_status_as_error(false)
            .https_only(tls.is_some());
        if let Some(t) = tls {
            b = b.tls_config(t.client_tls()?);
        }
        Ok(Self {
            agent: b.build().into(),
        })
    }

    /// POST JSON with extra headers; returns status and parsed body (Null if not JSON).
    pub(crate) fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &Value,
    ) -> Result<(u16, Value), Unreachable> {
        let mut rq = self.agent.post(url);
        for (k, v) in headers {
            rq = rq.header(*k, *v);
        }
        let mut resp = rq.send_json(body).map_err(|_| Unreachable)?;
        let code = resp.status().as_u16();
        let v = resp
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_json::<Value>()
            .unwrap_or(Value::Null);
        Ok((code, v))
    }
}

/// Address rule: with TLS, any `https://` host (the private CA authenticates it);
/// without TLS, plain HTTP only to loopback or a single-label internal name.
pub(crate) fn addr_ok(addr: &str, tls: bool) -> bool {
    if tls {
        return addr.starts_with("https://") && !addr[8..].contains('@');
    }
    crate::openbao::plain_http_ok(addr)
}
