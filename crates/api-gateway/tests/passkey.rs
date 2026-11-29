//! Passkey ceremonies against a software authenticator, including replay and tampering.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use http_body_util::BodyExt;
use mandate_api_gateway::persist::{Backend, Op, Persister};
use mandate_api_gateway::pg::Snapshot;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const ORIGIN: &str = "https://mandateofearth.com";
const RP: &str = "mandateofearth.com";

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl Backend for Recorder {
    fn apply(&mut self, op: Op) -> Result<(), String> {
        self.0.lock().unwrap().push(op);
        Ok(())
    }
}

struct Rig {
    ops: Recorder,
    app: axum::Router,
    cookie: String,
    key: SigningKey,
}

fn req(path: &str, body: Value, cookie: Option<&str>) -> Request<Body> {
    let mut r = Request::post(path)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

async fn send(app: &axum::Router, r: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let (p, b) = res.into_parts();
    let bytes = b.collect().await.unwrap().to_bytes();
    (
        p.status,
        p.headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn rig() -> Rig {
    let outbox = Arc::new(Outbox::default());
    let ops = Recorder::default();
    let empty = Snapshot {
        sessions: vec![],
        passkeys: vec![],
        ..Default::default()
    };
    let app = router(Arc::new(
        AppState::new(Config::default(), Arc::new(MockVault), outbox.clone())
            .with_persistence(Persister::spawn(ops.clone()), empty),
    ));
    send(
        &app,
        req("/v1/auth/request", json!({"email":"a@example.com"}), None),
    )
    .await;
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let (_, h, _) = send(&app, req("/v1/auth/verify", json!({"token": token}), None)).await;
    let cookie = h[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    Rig {
        ops,
        app,
        cookie,
        key: new_key(),
    }
}

fn new_key() -> SigningKey {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).unwrap();
    SigningKey::from_slice(&b).unwrap()
}

fn client_data(ty: &str, challenge: &str, origin: &str) -> Vec<u8> {
    json!({"type": ty, "challenge": challenge, "origin": origin})
        .to_string()
        .into_bytes()
}

fn auth_data(flags: u8, count: u32, cred: Option<(&[u8], &SigningKey)>) -> Vec<u8> {
    let mut d = Sha256::digest(RP.as_bytes()).to_vec();
    d.push(flags);
    d.extend(count.to_be_bytes());
    if let Some((id, key)) = cred {
        d.extend([0u8; 16]);
        d.extend((id.len() as u16).to_be_bytes());
        d.extend(id);
        let pt = key.verifying_key().to_sec1_point(false);
        let cose = ciborium::Value::Map(vec![
            (1.into(), 2.into()),
            (3.into(), (-7).into()),
            ((-1).into(), 1.into()),
            (
                (-2).into(),
                ciborium::Value::Bytes(pt.x().unwrap().to_vec()),
            ),
            (
                (-3).into(),
                ciborium::Value::Bytes(pt.y().unwrap().to_vec()),
            ),
        ]);
        ciborium::into_writer(&cose, &mut d).unwrap();
    }
    d
}

fn attestation(ad: Vec<u8>) -> String {
    let m = ciborium::Value::Map(vec![
        ("fmt".into(), "none".into()),
        ("attStmt".into(), ciborium::Value::Map(vec![])),
        ("authData".into(), ciborium::Value::Bytes(ad)),
    ]);
    let mut out = vec![];
    ciborium::into_writer(&m, &mut out).unwrap();
    B64.encode(out)
}

async fn register(r: &Rig, flags: u8, origin: &str) -> StatusCode {
    let (_, _, opts) = send(
        &r.app,
        req("/v1/passkeys/register/begin", json!({}), Some(&r.cookie)),
    )
    .await;
    let ch = opts["challenge"].as_str().unwrap().to_string();
    let ad = auth_data(flags, 0, Some((b"cred-1", &r.key)));
    let body = json!({"clientDataJSON": B64.encode(client_data("webauthn.create", &ch, origin)), "attestationObject": attestation(ad)});
    send(
        &r.app,
        req("/v1/passkeys/register/finish", body, Some(&r.cookie)),
    )
    .await
    .0
}

async fn assertion(
    r: &Rig,
    count: u32,
    flags: u8,
    key: &SigningKey,
) -> (StatusCode, axum::http::HeaderMap) {
    let (_, _, opts) = send(&r.app, req("/v1/auth/passkey/begin", json!({}), None)).await;
    let ch = opts["challenge"].as_str().unwrap().to_string();
    let cd = client_data("webauthn.get", &ch, ORIGIN);
    let ad = auth_data(flags, count, None);
    let sig: Signature = key.sign(&[&ad[..], &Sha256::digest(&cd)[..]].concat());
    let body = json!({"id": B64.encode(b"cred-1"), "clientDataJSON": B64.encode(&cd), "authenticatorData": B64.encode(&ad), "signature": B64.encode(sig.to_der().as_bytes())});
    let (s, h, _) = send(&r.app, req("/v1/auth/passkey/finish", body, None)).await;
    (s, h)
}

#[tokio::test]
async fn register_then_sign_in_with_passkey() {
    let r = rig().await;
    assert_eq!(register(&r, 0x45, ORIGIN).await, StatusCode::NO_CONTENT);
    let (s, h) = assertion(&r, 1, 0x05, &r.key).await;
    assert_eq!(s, StatusCode::OK);
    // The credential and its counter reach the database writer.
    let mut tries = 0;
    while r.ops.0.lock().unwrap().len() < 4 && tries < 100 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        tries += 1;
    }
    let ops = r.ops.0.lock().unwrap().clone();
    assert!(
        ops.iter()
            .any(|o| matches!(o, Op::PutCred(id, _, key, 0) if id == b"cred-1" && key.len() == 65)),
        "{ops:?}"
    );
    assert!(
        ops.iter()
            .any(|o| matches!(o, Op::SetCount(id, 1) if id == b"cred-1")),
        "{ops:?}"
    );
    let cookie = h[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let res = r
        .app
        .clone()
        .oneshot(
            Request::get("/v1/me")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn registration_rejects_wrong_origin_missing_uv_and_anonymous() {
    let r = rig().await;
    assert_eq!(
        register(&r, 0x45, "https://evil.example").await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(register(&r, 0x41, ORIGIN).await, StatusCode::UNAUTHORIZED); // no user verification
    assert_eq!(register(&r, 0x05, ORIGIN).await, StatusCode::BAD_REQUEST); // no attested credential data
    let (s, ..) = send(&r.app, req("/v1/passkeys/register/begin", json!({}), None)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn assertion_rejects_forgery_replay_and_counter_rollback() {
    let r = rig().await;
    register(&r, 0x45, ORIGIN).await;
    let other = new_key();
    assert_eq!(
        assertion(&r, 1, 0x05, &other).await.0,
        StatusCode::UNAUTHORIZED
    ); // wrong key
    assert_eq!(
        assertion(&r, 1, 0x01, &r.key).await.0,
        StatusCode::UNAUTHORIZED
    ); // no UV
    assert_eq!(assertion(&r, 5, 0x05, &r.key).await.0, StatusCode::OK);
    assert_eq!(
        assertion(&r, 5, 0x05, &r.key).await.0,
        StatusCode::UNAUTHORIZED
    ); // counter not increasing
    assert_eq!(
        assertion(&r, 4, 0x05, &r.key).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(assertion(&r, 6, 0x05, &r.key).await.0, StatusCode::OK);
}

#[tokio::test]
async fn challenge_is_single_use_and_garbage_is_rejected() {
    let r = rig().await;
    register(&r, 0x45, ORIGIN).await;
    let (_, _, opts) = send(&r.app, req("/v1/auth/passkey/begin", json!({}), None)).await;
    let ch = opts["challenge"].as_str().unwrap();
    let cd = client_data("webauthn.get", ch, ORIGIN);
    let ad = auth_data(0x05, 9, None);
    let sig: Signature = r.key.sign(&[&ad[..], &Sha256::digest(&cd)[..]].concat());
    let body = json!({"id": B64.encode(b"cred-1"), "clientDataJSON": B64.encode(&cd), "authenticatorData": B64.encode(&ad), "signature": B64.encode(sig.to_der().as_bytes())});
    assert_eq!(
        send(&r.app, req("/v1/auth/passkey/finish", body.clone(), None))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        send(&r.app, req("/v1/auth/passkey/finish", body, None))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    for bad in [
        json!({}),
        json!({"id":"!","clientDataJSON":"!","authenticatorData":"!","signature":"!"}),
        json!({"id":"a","clientDataJSON":"a","authenticatorData":"a","signature":"a","x":1}),
    ] {
        assert_eq!(
            send(&r.app, req("/v1/auth/passkey/finish", bad, None))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
}
