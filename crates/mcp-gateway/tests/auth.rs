//! Access tokens: only a fresh, audience-bound, Ed25519-signed token for this resource gets in.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use mandate_mcp_gateway::auth::{require_token, AuthConfig};
use mandate_types::PlayerId;
use serde_json::{json, Value};
use tower::ServiceExt;

const NOW: u64 = 1_800_000_000;
const RES: &str = "https://mandateofearth.com/mcp";
const ISS: &str = "https://mandateofearth.com";

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

fn cfg() -> AuthConfig {
    AuthConfig {
        resource: RES.into(),
        issuer: ISS.into(),
        keys: HashMap::from([("k1".to_owned(), key().verifying_key())]),
    }
}

fn claims() -> Value {
    json!({"iss": ISS, "sub": "pl_42", "aud": RES, "client_id": "claude", "scope": "play",
           "iat": NOW - 10, "exp": NOW + 600, "jti": "j1"})
}

fn sign_with(header: Value, claims: &Value, k: &SigningKey) -> String {
    let h = URL_SAFE_NO_PAD.encode(header.to_string());
    let p = URL_SAFE_NO_PAD.encode(claims.to_string());
    let sig = k.sign(format!("{h}.{p}").as_bytes());
    format!("{h}.{p}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
}

fn sign(claims: &Value) -> String {
    sign_with(
        json!({"alg": "EdDSA", "typ": "at+jwt", "kid": "k1"}),
        claims,
        &key(),
    )
}

fn with(f: impl FnOnce(&mut Value)) -> String {
    let mut c = claims();
    f(&mut c);
    sign(&c)
}

#[test]
fn good_token_names_the_player() {
    assert_eq!(
        cfg().verify(&sign(&claims()), NOW),
        Ok(PlayerId::new("pl_42"))
    );
    let multi = with(|c| c["aud"] = json!(["https://other.example", RES]));
    assert!(cfg().verify(&multi, NOW).is_ok());
}

#[test]
fn bad_tokens_are_refused() {
    let c = cfg();
    let cases = [
        (
            "other audience",
            with(|c| c["aud"] = json!("https://mandateofearth.com/api")),
        ),
        (
            "other issuer",
            with(|c| c["iss"] = json!("https://evil.example")),
        ),
        ("expired", with(|c| c["exp"] = json!(NOW))),
        ("from the future", with(|c| c["iat"] = json!(NOW + 120))),
        (
            "lives too long",
            with(|c| {
                c["iat"] = json!(NOW - 10);
                c["exp"] = json!(NOW + 3600)
            }),
        ),
        ("no play scope", with(|c| c["scope"] = json!("read"))),
        (
            "email as subject",
            with(|c| c["sub"] = json!("mike@example.com")),
        ),
        (
            "alg none",
            sign_with(
                json!({"alg": "none", "typ": "at+jwt", "kid": "k1"}),
                &claims(),
                &key(),
            ),
        ),
        (
            "id token typ",
            sign_with(
                json!({"alg": "EdDSA", "typ": "JWT", "kid": "k1"}),
                &claims(),
                &key(),
            ),
        ),
        (
            "unknown kid",
            sign_with(
                json!({"alg": "EdDSA", "typ": "at+jwt", "kid": "k2"}),
                &claims(),
                &key(),
            ),
        ),
        (
            "wrong key",
            sign_with(
                json!({"alg": "EdDSA", "typ": "at+jwt", "kid": "k1"}),
                &claims(),
                &SigningKey::from_bytes(&[9u8; 32]),
            ),
        ),
        ("too long", "a".repeat(5000)),
        ("garbage", "not.a.token".into()),
        ("four parts", format!("{}.x", sign(&claims()))),
    ];
    for (why, t) in cases {
        assert!(c.verify(&t, NOW).is_err(), "{why} was accepted");
    }
    // Tampering with the claims breaks the signature.
    let t = sign(&claims());
    let mut parts: Vec<&str> = t.split('.').collect();
    let admin = with(|c| c["sub"] = json!("admin"));
    parts[1] = admin.split('.').nth(1).unwrap();
    assert!(c.verify(&parts.join("."), NOW).is_err());
}

#[test]
fn jwks_and_metadata() {
    let x = URL_SAFE_NO_PAD.encode(key().verifying_key().to_bytes());
    let jwks =
        json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "kid": "k1", "x": x, "use": "sig"}]});
    let keys = AuthConfig::keys_from_jwks(&jwks.to_string()).unwrap();
    assert!(keys.contains_key("k1"));
    assert!(
        AuthConfig::keys_from_jwks(r#"{"keys":[{"kty":"RSA","crv":"","kid":"r","x":""}]}"#)
            .is_err()
    );
    let m = cfg().metadata();
    assert_eq!(m["resource"], RES);
    assert_eq!(m["authorization_servers"][0], ISS);
}

#[tokio::test]
async fn middleware_challenges_without_a_token() {
    let app = axum::Router::new()
        .route("/mcp", axum::routing::post(|| async { "ok" }))
        .layer(axum::middleware::from_fn_with_state(
            Arc::new(cfg()),
            require_token,
        ));
    let res = app
        .clone()
        .oneshot(Request::post("/mcp").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let www = res.headers()[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(
        www.contains(
            r#"resource_metadata="https://mandateofearth.com/.well-known/oauth-protected-resource""#
        ),
        "{www}"
    );
    let bad = Request::post("/mcp")
        .header(header::AUTHORIZATION, "Bearer x.y.z")
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(bad).await.unwrap();
    assert!(res.headers()[header::WWW_AUTHENTICATE]
        .to_str()
        .unwrap()
        .contains("invalid_token"));
}

#[test]
fn resource_documentation_links_a_page_the_site_serves() {
    let doc = cfg().metadata()["resource_documentation"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = doc.strip_prefix("https://mandateofearth.com/").unwrap();
    let page = format!(
        "{}/../../web/site/{path}index.html",
        env!("CARGO_MANIFEST_DIR")
    );
    assert!(
        std::path::Path::new(&page).exists(),
        "{doc} has no page in web/site"
    );
}
