//! Authorization request and consent flow, up to the issued code.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::oauth::OAuth;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

const ISS: &str = "https://mandateofearth.com";
const AUD: &str = "https://mandateofearth.com/mcp";
const ORIGIN: &str = "https://mandateofearth.com";
const CB: &str = "https://claude.ai/api/mcp/auth_callback";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

struct Rig {
    app: axum::Router,
    cookie: String,
    client_id: String,
    clock: Arc<AtomicU64>,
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

fn post(path: &str, body: Value, cookie: Option<&str>, origin: bool) -> Request<Body> {
    let mut r = Request::post(path).header(header::CONTENT_TYPE, "application/json");
    if origin {
        r = r.header(header::ORIGIN, ORIGIN);
    }
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

async fn rig() -> Rig {
    let outbox = Arc::new(Outbox::default());
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let c = clock.clone();
    let st = AppState::with_clock(
        Config::default(),
        Arc::new(MockVault),
        outbox.clone(),
        Box::new(move || c.load(Ordering::SeqCst)),
    )
    .with_oauth(OAuth::new([7u8; 32], ISS, AUD));
    let app = router(Arc::new(st));
    send(
        &app,
        post(
            "/v1/auth/request",
            json!({"email":"a@example.com"}),
            None,
            true,
        ),
    )
    .await;
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let (_, h, _) = send(
        &app,
        post("/v1/auth/verify", json!({"token": token}), None, true),
    )
    .await;
    let cookie = h[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let (_, _, reg) = send(
        &app,
        post(
            "/oauth/register",
            json!({"client_name":"Claude","redirect_uris":[CB]}),
            None,
            false,
        ),
    )
    .await;
    Rig {
        app,
        cookie,
        client_id: reg["client_id"].as_str().unwrap().to_string(),
        clock,
    }
}

fn authorize_url(r: &Rig, extra: &str) -> String {
    let enc = |s: &str| form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    format!("/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&code_challenge={CHALLENGE}&code_challenge_method=S256&state=xyz{extra}", enc(&r.client_id), enc(CB))
}

async fn authorize(r: &Rig, extra: &str) -> (StatusCode, axum::http::HeaderMap) {
    let (s, h, _) = send(
        &r.app,
        Request::get(authorize_url(r, extra))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    (s, h)
}

fn request_param(h: &axum::http::HeaderMap) -> String {
    let loc = h[header::LOCATION].to_str().unwrap();
    assert!(
        loc.starts_with(&format!("{ISS}/oauth/consent?request=")),
        "{loc}"
    );
    loc.split("request=").nth(1).unwrap().to_string()
}

#[tokio::test]
async fn authorize_then_approve_returns_a_code_to_the_registered_redirect() {
    let r = rig().await;
    let (s, h) = authorize(
        &r,
        "&scope=play&resource=https%3A%2F%2Fmandateofearth.com%2Fmcp",
    )
    .await;
    assert_eq!(s, StatusCode::FOUND);
    let request = request_param(&h);
    let get = Request::get(format!("/v1/oauth/request?request={request}"))
        .header(header::COOKIE, &r.cookie)
        .body(Body::empty())
        .unwrap();
    let (s, _, info) = send(&r.app, get).await;
    assert_eq!(
        (s, info["client_name"].as_str(), info["scope"].as_str()),
        (StatusCode::OK, Some("Claude"), Some("play"))
    );
    let (s, _, out) = send(
        &r.app,
        post(
            "/v1/oauth/consent",
            json!({"request": request, "approve": true}),
            Some(&r.cookie),
            true,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let url = out["redirect"].as_str().unwrap();
    assert!(url.starts_with(&format!("{CB}?code=")), "{url}");
    assert!(url.contains("&state=xyz") && url.contains("&iss="), "{url}");
}

#[tokio::test]
async fn denial_redirects_with_access_denied_and_no_code() {
    let r = rig().await;
    let request = request_param(&authorize(&r, "").await.1);
    let (_, _, out) = send(
        &r.app,
        post(
            "/v1/oauth/consent",
            json!({"request": request, "approve": false}),
            Some(&r.cookie),
            true,
        ),
    )
    .await;
    let url = out["redirect"].as_str().unwrap();
    assert!(
        url.contains("error=access_denied") && !url.contains("code="),
        "{url}"
    );
}

#[tokio::test]
async fn bad_requests_are_shown_not_redirected() {
    let r = rig().await;
    let enc = |s: &str| form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    // Unregistered redirect URI, forged client id, missing or weak PKCE, wrong resource or scope.
    let cases = [
        authorize_url(&r, "").replace(&enc(CB), &enc("https://evil.example/cb")),
        authorize_url(&r, "").replace(&r.client_id[..10], "AAAAAAAAAA"),
        authorize_url(&r, "").replace("S256", "plain"),
        authorize_url(&r, "").replace(&format!("&code_challenge={CHALLENGE}"), ""),
        authorize_url(&r, "&resource=https%3A%2F%2Fother.example"),
        authorize_url(&r, "&scope=admin"),
        authorize_url(&r, "").replace("response_type=code", "response_type=token"),
    ];
    for url in cases {
        let (s, h, _) = send(&r.app, Request::get(&url).body(Body::empty()).unwrap()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{url}");
        assert!(!h.contains_key(header::LOCATION), "{url}");
    }
}

#[tokio::test]
async fn consent_needs_a_session_and_origin_and_a_genuine_unexpired_request() {
    let r = rig().await;
    let request = request_param(&authorize(&r, "").await.1);
    let body = json!({"request": request, "approve": true});
    assert_eq!(
        send(&r.app, post("/v1/oauth/consent", body.clone(), None, true))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(
            &r.app,
            post("/v1/oauth/consent", body, Some(&r.cookie), false)
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let tampered = format!("{}A", request);
    assert_eq!(
        send(
            &r.app,
            post(
                "/v1/oauth/consent",
                json!({"request": tampered, "approve": true}),
                Some(&r.cookie),
                true
            )
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    r.clock.fetch_add(601, Ordering::SeqCst);
    assert_eq!(
        send(
            &r.app,
            post(
                "/v1/oauth/consent",
                json!({"request": request, "approve": true}),
                Some(&r.cookie),
                true
            )
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}
