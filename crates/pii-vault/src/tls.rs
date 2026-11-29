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

#[cfg(test)]
pub(crate) mod testpki {
    //! A throwaway CA and leaf certificates for tests.
    use super::TlsFiles;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};

    pub struct Ca {
        cert: rcgen::Certificate,
        key: KeyPair,
    }

    impl Ca {
        pub fn new() -> Self {
            let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
            p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            let key = KeyPair::generate().unwrap();
            Self {
                cert: p.self_signed(&key).unwrap(),
                key,
            }
        }

        /// A leaf for `name` (also valid for 127.0.0.1 and localhost), signed by this CA.
        pub fn leaf(&self, name: &str) -> TlsFiles {
            let p =
                CertificateParams::new(vec![name.into(), "localhost".into(), "127.0.0.1".into()])
                    .unwrap();
            let key = KeyPair::generate().unwrap();
            let cert = p.signed_by(&key, &self.cert, &self.key).unwrap();
            TlsFiles {
                ca: self.cert.pem().into_bytes(),
                cert: cert.pem().into_bytes(),
                key: key.serialize_pem().into_bytes(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testpki::Ca;
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// One-shot-per-connection HTTPS server requiring client certs; echoes "ok".
    fn https_server(files: TlsFiles) -> String {
        let cfg = files.server_config().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://localhost:{}", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let cfg = cfg.clone();
                std::thread::spawn(move || {
                    let conn = rustls::ServerConnection::new(cfg).unwrap();
                    let mut tls = rustls::StreamOwned::new(conn, s);
                    let mut r = BufReader::new(&mut tls);
                    let (mut line, mut len) = (String::new(), 0);
                    while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                        let lower = line.to_ascii_lowercase();
                        if let Some(v) = lower.strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap_or(0);
                        }
                        line.clear();
                    }
                    // Read the whole body: closing with unread input sends a TCP
                    // reset, which can reach the client before the response.
                    let _ = std::io::Read::read_exact(&mut r, &mut vec![0; len]);
                    let body = r#"{"ok":true}"#;
                    let _ = write!(
                        tls,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    tls.conn.send_close_notify();
                    let _ = tls.flush();
                });
            }
        });
        url
    }

    fn get(url: &str, files: &TlsFiles) -> Result<(u16, Value), Unreachable> {
        Http::new(Duration::from_secs(5), Some(files))
            .unwrap()
            .post(url, &[], &serde_json::json!({}))
    }

    #[test]
    fn mutual_tls_with_the_private_ca() {
        let ca = Ca::new();
        let url = https_server(ca.leaf("pii-vault"));
        let (code, v) = get(&url, &ca.leaf("api-gateway"))
            .ok()
            .expect("mTLS round trip");
        assert_eq!((code, v["ok"].as_bool()), (200, Some(true)));
    }

    #[test]
    fn client_from_another_ca_is_refused() {
        let url = https_server(Ca::new().leaf("pii-vault"));
        assert!(get(&url, &Ca::new().leaf("intruder")).is_err());
    }

    #[test]
    fn server_from_another_ca_is_refused() {
        let ours = Ca::new();
        let url = https_server(Ca::new().leaf("pii-vault"));
        // Our client cert is fine, but the server's cert is not from our CA.
        assert!(get(&url, &ours.leaf("api-gateway")).is_err());
    }

    #[test]
    fn tls_requires_https_and_redacts_debug() {
        assert!(!addr_ok("http://pii-vault:8080", true));
        assert!(!addr_ok("https://user@pii-vault:8443", true));
        assert!(addr_ok("https://pii-vault:8443", true));
        let f = Ca::new().leaf("x");
        assert_eq!(format!("{f:?}"), "TlsFiles(<redacted>)");
        assert!(
            get("http://127.0.0.1:9", &f).is_err(),
            "https_only agent refuses http"
        );
    }
}
