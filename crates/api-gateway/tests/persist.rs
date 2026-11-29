//! Changes are queued for the database, and saved state is loaded back at start.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use mandate_api_gateway::persist::{Backend, Op, Persister};
use mandate_api_gateway::pg::Snapshot;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl Backend for Recorder {
    fn apply(&mut self, op: Op) -> Result<(), String> {
        self.0.lock().unwrap().push(op);
        Ok(())
    }
}

fn post(path: &str, body: &str, cookie: Option<&str>) -> Request<Body> {
    let mut r = Request::post(path)
        .header(header::ORIGIN, "https://mandateofearth.com")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

#[tokio::test]
async fn sign_in_and_logout_are_queued_and_a_saved_session_is_restored() {
    let rec = Recorder::default();
    let outbox = Arc::new(Outbox::default());
    let empty = Snapshot {
        sessions: vec![],
        passkeys: vec![],
        ..Default::default()
    };
    let st = Arc::new(
        AppState::new(Config::default(), Arc::new(MockVault), outbox.clone())
            .with_persistence(Persister::spawn(rec.clone()), empty),
    );
    let app = router(st.clone());
    app.clone()
        .oneshot(post(
            "/v1/auth/request",
            r#"{"email":"a@example.com"}"#,
            None,
        ))
        .await
        .unwrap();
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let res = app
        .clone()
        .oneshot(post(
            "/v1/auth/verify",
            &format!(r#"{{"token":"{token}"}}"#),
            None,
        ))
        .await
        .unwrap();
    let cookie = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    app.clone()
        .oneshot(post("/v1/auth/logout", "", Some(&cookie)))
        .await
        .unwrap();
    drop(app);
    Arc::try_unwrap(st).ok().unwrap().shutdown_persistence();
    let ops = rec.0.lock().unwrap().clone();
    let secret = cookie.split('=').nth(1).unwrap();
    let id: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
    assert!(
        matches!(&ops[0], Op::PutSession(i, p, _) if *i == id && p.starts_with("p_")),
        "{ops:?}"
    );
    assert_eq!(ops[1], Op::DelSession(id));
    assert_eq!(ops.len(), 2);

    // A fresh process loads a saved session and honours its cookie.
    let secret = "S".repeat(43);
    let saved: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
    let snap = Snapshot {
        sessions: vec![(saved, "p_saved".into(), u64::MAX)],
        passkeys: vec![],
        ..Default::default()
    };
    let st = AppState::new(Config::default(), Arc::new(MockVault), outbox)
        .with_persistence(Persister::spawn(Recorder::default()), snap);
    let me = Request::get("/v1/me")
        .header(header::COOKIE, format!("__Host-mandate_session={secret}"))
        .body(Body::empty())
        .unwrap();
    let res = router(Arc::new(st)).oneshot(me).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}
