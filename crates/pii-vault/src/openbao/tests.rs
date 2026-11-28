//! Tests against a minimal in-process imitation of the transit API.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use super::*;
use crate::{LocalKeyService, MemoryStore, Vault};

const TOKEN: &str = "test-token-not-a-secret";

/// Serves transit `datakey`, `decrypt` and `hmac`, backed by a LocalKeyService.
fn mock_transit() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let ks = Arc::new(LocalKeyService::ephemeral().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let ks = ks.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let (mut len, mut token) = (0usize, String::new());
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap();
                    match k.to_ascii_lowercase().as_str() {
                        "content-length" => len = v.trim().parse().unwrap(),
                        "x-vault-token" => token = v.trim().to_string(),
                        _ => {}
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let (status, out) = if token != TOKEN {
                    (403, json!({ "errors": ["permission denied"] }))
                } else {
                    route(&ks, &path, &req)
                };
                let out = out.to_string();
                let mut s = stream;
                write!(
                    s,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                    out.len()
                )
                .unwrap();
            });
        }
    });
    addr
}

fn route(ks: &LocalKeyService, path: &str, req: &Value) -> (u16, Value) {
    match path {
        "/v1/transit/datakey/plaintext/pii-kek" => {
            let (k, w) = ks.generate_data_key().unwrap();
            (
                200,
                json!({ "data": { "plaintext": B64.encode(k.0), "ciphertext": format!("vault:v1:{}", w.0) } }),
            )
        }
        "/v1/transit/decrypt/pii-kek" => {
            let ct = req["ciphertext"].as_str().unwrap_or("");
            match ct
                .strip_prefix("vault:v1:")
                .map(|w| ks.unwrap_data_key(&WrappedKey(w.into())))
            {
                Some(Ok(k)) => (200, json!({ "data": { "plaintext": B64.encode(k.0) } })),
                _ => (
                    400,
                    json!({ "errors": ["cipher: message authentication failed"] }),
                ),
            }
        }
        "/v1/transit/rewrap/pii-kek" => {
            let ct = req["ciphertext"].as_str().unwrap_or("");
            match ct
                .strip_prefix("vault:v1:")
                .map(|w| ks.rewrap_data_key(&WrappedKey(w.into())))
            {
                Some(Ok(w)) => (
                    200,
                    json!({ "data": { "ciphertext": format!("vault:v2:{}", w.0) } }),
                ),
                _ => (400, json!({ "errors": ["invalid ciphertext"] })),
            }
        }
        "/v1/transit/hmac/pii-blind-index/sha2-256" => {
            let input = B64.decode(req["input"].as_str().unwrap_or("")).unwrap();
            let mac = ks.blind_index(&input).unwrap();
            (
                200,
                json!({ "data": { "hmac": format!("vault:v1:{}", B64.encode(mac.0)) } }),
            )
        }
        "/v1/auth/token/renew-self" => (200, json!({ "auth": { "lease_duration": 2764800 } })),
        _ => (404, json!({ "errors": [] })),
    }
}

fn client(addr: &str, token: &str) -> OpenBaoKeyService {
    OpenBaoKeyService::new(OpenBaoConfig::new(addr, token)).unwrap()
}

#[test]
fn data_keys_round_trip_through_transit() {
    let bao = client(&mock_transit(), TOKEN);
    let (k, w) = bao.generate_data_key().unwrap();
    assert!(w.0.starts_with("vault:v1:"));
    assert_eq!(bao.unwrap_data_key(&w).unwrap().0, k.0);
    let tampered = WrappedKey(w.0.replacen("vault:v1:", "vault:v1:00", 1));
    assert!(bao.unwrap_data_key(&tampered).is_err());
}

#[test]
fn rewrap_goes_through_transit() {
    let bao = client(&mock_transit(), TOKEN);
    let (_, w) = bao.generate_data_key().unwrap();
    let w2 = bao.rewrap_data_key(&w).unwrap();
    assert!(w2.0.starts_with("vault:v2:"));
    assert!(bao
        .rewrap_data_key(&WrappedKey("vault:v1:zz".into()))
        .is_err());
}

#[test]
fn token_renews() {
    client(&mock_transit(), TOKEN).renew_token().unwrap();
    assert!(client(&mock_transit(), "bad").renew_token().is_err());
}

#[test]
fn blind_index_is_stable() {
    let bao = client(&mock_transit(), TOKEN);
    assert_eq!(
        bao.blind_index(b"a").unwrap(),
        bao.blind_index(b"a").unwrap()
    );
    assert_ne!(
        bao.blind_index(b"a").unwrap(),
        bao.blind_index(b"b").unwrap()
    );
}

#[test]
fn whole_vault_works_over_openbao() {
    let v = Vault::new(client(&mock_transit(), TOKEN), MemoryStore::default());
    let p = mandate_types::PlayerId::new("alice");
    v.set_email(&p, "a@x.com").unwrap();
    assert_eq!(v.email_of(&p).unwrap().unwrap().as_str(), "a@x.com");
    assert_eq!(v.owner_of_email("A@X.com").unwrap(), Some(p));
}

#[test]
fn wrong_token_is_refused_without_leaking_it() {
    let err = client(&mock_transit(), "wrong-token")
        .generate_data_key()
        .unwrap_err();
    assert_eq!(err, VaultError::KeyService("status 403".into()));
    assert!(!err.to_string().contains("wrong-token"));
}

#[test]
fn refuses_non_internal_addresses_and_bad_names() {
    let ok = |a: &str| OpenBaoKeyService::new(OpenBaoConfig::new(a, "t")).is_ok();
    assert!(ok("http://openbao:8200"));
    assert!(ok("http://127.0.0.1:8200"));
    for bad in [
        "http://bao.example.com:8200",
        "https://bao.example.com:8200",
        "http://10.0.0.5:8200",
        "http://user@evil.com:8200",
        "ftp://openbao",
    ] {
        assert!(!ok(bad), "{bad}");
    }
    let mut cfg = OpenBaoConfig::new("http://openbao:8200", "t");
    cfg.kek_key = "../sys".into();
    assert!(OpenBaoKeyService::new(cfg).is_err());
}

#[test]
fn unreachable_server_is_an_error() {
    // Port 9 (discard) on loopback is closed in CI containers.
    let err = client("http://127.0.0.1:9", TOKEN)
        .blind_index(b"x")
        .unwrap_err();
    assert_eq!(err, VaultError::KeyService("unreachable".into()));
}
