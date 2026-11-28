//! OAuth server basics: metadata, key set, stateless client registration, access tokens.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use http_body_util::BodyExt;
use mandate_api_gateway::oauth::{Client, OAuth};
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use mandate_types::PlayerId;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const ISS: &str = "https://mandateofearth.com";
const AUD: &str = "https://mandateofearth.com/mcp";

fn app() -> axum::Router {
    let st = AppState::new(
        Config::default(),
        Arc::new(MockVault),
        Arc::new(Outbox::default()),
    )
    .with_oauth(OAuth::new([7u8; 32], ISS, AUD));
    router(Arc::new(st))
}

async fn send(app: &axum::Router, r: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let (p, b) = res.into_parts();
    (
        p.status,
        serde_json::from_slice(&b.collect().await.unwrap().to_bytes()).unwrap_or(Value::Null),
    )
}

fn register(body: Value) -> Request<Body> {
    // Server to server: no Origin header.
    Request::post("/oauth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn publishes_metadata_and_a_key_set() {
    let a = app();
    let (s, m) = send(
        &a,
        Request::get("/.well-known/oauth-authorization-server")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(m["issuer"], ISS);
    assert_eq!(m["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(m["registration_endpoint"], format!("{ISS}/oauth/register"));
    let (_, k) = send(
        &a,
        Request::get("/.well-known/jwks.json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(k["keys"][0]["crv"], "Ed25519");
    assert!(
        k["keys"][0].get("d").is_none(),
        "never publish the private key"
    );
}

#[tokio::test]
async fn disabled_without_a_signing_key() {
    let st = AppState::new(
        Config::default(),
        Arc::new(MockVault),
        Arc::new(Outbox::default()),
    );
    let (s, _) = send(
        &router(Arc::new(st)),
        Request::get("/.well-known/jwks.json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn registers_a_client_and_the_id_cannot_be_forged_or_altered() {
    let a = app();
    let (s, r) = send(&a, register(json!({"client_name":"Claude","redirect_uris":["https://claude.ai/api/mcp/auth_callback"],"extra":1}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let id = r["client_id"].as_str().unwrap().to_string();
    let o = OAuth::new([7u8; 32], ISS, AUD);
    assert_eq!(
        o.verify_client_id(&id),
        Some(Client {
            n: "Claude".into(),
            r: vec!["https://claude.ai/api/mcp/auth_callback".into()]
        })
    );
    // Different key, tampered payload, garbage.
    assert!(OAuth::new([8u8; 32], ISS, AUD)
        .verify_client_id(&id)
        .is_none());
    let (payload, sig) = id.split_once('.').unwrap();
    let evil = B64.encode(json!({"n":"Claude","r":["https://evil.example/cb"]}).to_string());
    assert!(o.verify_client_id(&format!("{evil}.{sig}")).is_none());
    assert!(o.verify_client_id(&format!("{payload}.AAAA")).is_none());
    assert!(o.verify_client_id("nope").is_none());
}

#[tokio::test]
async fn rejects_unsafe_registrations() {
    let a = app();
    let bad = [
        json!({"redirect_uris": []}),
        json!({"redirect_uris": ["http://evil.example/cb"]}),
        json!({"redirect_uris": ["https://x.example/cb#frag"]}),
        json!({"redirect_uris": ["https://user@x.example/cb"]}),
        json!({"redirect_uris": ["javascript:alert(1)"]}),
        json!({"redirect_uris": ["https://x.example/a b"]}),
        json!({"redirect_uris": ["https://a.example/1","https://a.example/2","https://a.example/3","https://a.example/4","https://a.example/5","https://a.example/6"]}),
        json!({"redirect_uris": ["https://x.example/cb"], "token_endpoint_auth_method": "client_secret_basic"}),
        json!({"redirect_uris": ["https://x.example/cb"], "client_name": "x".repeat(61)}),
        json!({"redirect_uris": ["https://x.example/cb"], "client_name": "bad\u{7}name"}),
    ];
    for b in bad {
        assert_eq!(
            send(&a, register(b.clone())).await.0,
            StatusCode::BAD_REQUEST,
            "{b}"
        );
    }
    let ok = json!({"redirect_uris": ["http://127.0.0.1:8123/cb", "http://localhost/cb"]});
    assert_eq!(send(&a, register(ok)).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn registration_is_rate_limited() {
    let a = app();
    let mut denied = 0;
    for _ in 0..25 {
        if send(
            &a,
            register(json!({"redirect_uris": ["https://x.example/cb"]})),
        )
        .await
        .0 == StatusCode::TOO_MANY_REQUESTS
        {
            denied += 1;
        }
    }
    assert_eq!(denied, 5);
}

#[test]
fn access_tokens_follow_rfc_9068_and_expire() {
    let o = OAuth::new([7u8; 32], ISS, AUD);
    let t = o.mint_access_token(&PlayerId::new("p_1"), "cid", "play", 1000);
    let (h, rest) = t.split_once('.').unwrap();
    let header: Value = serde_json::from_slice(&B64.decode(h).unwrap()).unwrap();
    assert_eq!(
        (header["alg"].as_str(), header["typ"].as_str()),
        (Some("EdDSA"), Some("at+jwt"))
    );
    let claims = o.verify_access_token(&t, 1001).unwrap();
    assert_eq!(claims["sub"], "p_1");
    assert_eq!(claims["aud"], AUD);
    assert_eq!(claims["exp"], 1900);
    assert!(rest.split('.').count() == 2);
    assert!(o.verify_access_token(&t, 1900).is_none(), "expired");
    assert!(
        OAuth::new([9u8; 32], ISS, AUD)
            .verify_access_token(&t, 1001)
            .is_none(),
        "wrong key"
    );
    assert!(
        OAuth::new([7u8; 32], ISS, "https://other.example")
            .verify_access_token(&t, 1001)
            .is_none(),
        "wrong audience"
    );
    let mut forged = t.clone();
    forged.replace_range(forged.len() - 3.., "AAA");
    assert!(o.verify_access_token(&forged, 1001).is_none());
}
