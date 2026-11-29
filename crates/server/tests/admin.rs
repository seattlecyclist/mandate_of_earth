//! The admin console is reachable only with an admin's live session.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{AppState, Config, Outbox};
use mandate_server::admin::{self, Admins, Console};
use mandate_types::services::PiiVault;
use mandate_types::{PlayerId, Result};
use tower::ServiceExt;

const ORIGIN: &str = "https://mandateofearth.com";
const BOSS: &str = "boss@example.test";

/// A vault that remembers emails in memory.
#[derive(Default)]
struct Vault(Mutex<HashMap<String, PlayerId>>);

impl PiiVault for Vault {
    fn store_email(&self, p: &PlayerId, email: &str) -> Result<String> {
        self.0.lock().unwrap().insert(email.into(), p.clone());
        Ok("blind".into())
    }
    fn find_by_email(&self, email: &str) -> Result<Option<PlayerId>> {
        Ok(self.0.lock().unwrap().get(email).cloned())
    }
    fn email_of(&self, _: &PlayerId) -> Result<Option<String>> {
        Ok(None)
    }
    fn store_social_token(&self, _: &PlayerId, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    fn social_token(&self, _: &PlayerId, _: &str) -> Result<Option<String>> {
        Ok(None)
    }
    fn forget_player(&self, _: &PlayerId) -> Result<u64> {
        Ok(0)
    }
}

struct Rig {
    app: axum::Router,
    outbox: Arc<Outbox>,
}

fn rig(admin_emails: &[&str]) -> Rig {
    let vault: Arc<Vault> = Arc::default();
    let outbox = Arc::new(Outbox::default());
    let admins = Arc::new(Admins::new(
        admin_emails.iter().map(|e| e.to_string()).collect(),
        vault.clone(),
    ));
    let seen = admins.clone();
    let api = Arc::new(
        AppState::new(Config::default(), vault, outbox.clone())
            .with_signup_hook(Arc::new(move |_| seen.refresh_soon())),
    );
    let console = Arc::new(Console::new(api.clone(), admins));
    let app = mandate_api_gateway::router(api).merge(admin::router(console));
    Rig { app, outbox }
}

async fn call(r: &Rig, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let res = r.app.clone().oneshot(req).await.unwrap();
    let (p, b) = res.into_parts();
    let body = String::from_utf8_lossy(&b.collect().await.unwrap().to_bytes()).into();
    (p.status, p.headers, body)
}

fn post(path: &str, body: String) -> Request<Body> {
    Request::post(path)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap()
}

/// Sign in by email; returns the `Cookie` header value.
async fn sign_in(r: &Rig, email: &str) -> String {
    let (s, _, _) = call(
        r,
        post("/v1/auth/request", format!(r#"{{"email":"{email}"}}"#)),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let token = r.outbox.0.lock().unwrap().last().unwrap().1.clone();
    let (s, h, _) = call(
        r,
        post("/v1/auth/verify", format!(r#"{{"token":"{token}"}}"#)),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let c = h.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    c.split(';').next().unwrap().to_owned()
}

fn get(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::get(path);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::empty()).unwrap()
}

const PATHS: [&str; 5] = [
    "/v1/admin",
    "/v1/admin/",
    "/v1/admin/console.js",
    "/v1/admin/console.css",
    "/v1/admin/api/metrics",
];

#[tokio::test]
async fn signed_out_and_non_admins_get_a_bare_404() {
    let r = rig(&[BOSS]);
    let other = sign_in(&r, "someone@example.test").await;
    for p in PATHS {
        for cookie in [
            None,
            Some(other.as_str()),
            Some("__Host-mandate_session=forged"),
        ] {
            let mut got = call(&r, get(p, cookie)).await;
            // hyper writes `content-length: 0` on the wire for both anyway.
            got.1.remove(header::CONTENT_LENGTH);
            // Exactly what a path that does not exist at all gets.
            let none = call(&r, get("/v1/nope", cookie)).await;
            assert_eq!(got.0, StatusCode::NOT_FOUND, "{p} {cookie:?}");
            assert_eq!((got.1, got.2), (none.1, none.2), "{p} {cookie:?}");
        }
    }
}

#[tokio::test]
async fn the_seeded_admin_gets_in_with_strict_headers() {
    let r = rig(&[BOSS]);
    let boss = sign_in(&r, BOSS).await;
    for p in PATHS {
        let (s, h, _) = call(&r, get(p, Some(&boss))).await;
        assert_eq!(s, StatusCode::OK, "{p}");
        let csp = h["content-security-policy"].to_str().unwrap();
        assert!(csp.contains("frame-ancestors 'none'") && csp.contains("script-src 'self'"));
        assert_eq!(h["cache-control"], "no-store");
    }
    let (_, _, body) = call(&r, get("/v1/admin/api/metrics", Some(&boss))).await;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(v["server"]["build"].is_string());
    assert!(!body.contains(BOSS), "the console never shows emails");
}

#[tokio::test]
async fn no_admin_configured_means_no_console() {
    let r = rig(&[]);
    let anyone = sign_in(&r, BOSS).await;
    for p in PATHS {
        let (s, _, _) = call(&r, get(p, Some(&anyone))).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
}

#[test]
fn admin_emails_are_normalised_and_typos_fail_closed() {
    use mandate_server::settings::admin_emails;
    assert_eq!(admin_emails(" Boss@Example.TEST ,").unwrap(), vec![BOSS]);
    assert!(admin_emails("not-an-email").is_err());
    assert!(admin_emails("").unwrap().is_empty());
}
