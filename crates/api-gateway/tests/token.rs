//! Token endpoint: code exchange with PKCE, refresh rotation, and reuse revocation.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::oauth::OAuth;
use mandate_api_gateway::persist::{Backend, Op, Persister};
use mandate_api_gateway::pg::Snapshot;
use mandate_api_gateway::token::Grant;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_types::mocks::MockVault;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

const ISS: &str = "https://mandateofearth.com";
const AUD: &str = "https://mandateofearth.com/mcp";
const CB: &str = "https://claude.ai/api/mcp/auth_callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

struct Rig {
    app: axum::Router,
    cookie: String,
    client_id: String,
    clock: Arc<AtomicU64>,
}

async fn send(app: &axum::Router, r: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let (p, b) = res.into_parts();
    (
        p.status,
        serde_json::from_slice(&b.collect().await.unwrap().to_bytes()).unwrap_or(Value::Null),
    )
}

fn json_post(path: &str, body: Value, cookie: Option<&str>, origin: bool) -> Request<Body> {
    let mut r = Request::post(path).header(header::CONTENT_TYPE, "application/json");
    if origin {
        r = r.header(header::ORIGIN, "https://mandateofearth.com");
    }
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

fn form(fields: &[(&str, &str)]) -> Request<Body> {
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish();
    Request::post("/oauth/token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .unwrap()
}

async fn rig() -> Rig {
    rig_with(None).await
}

async fn rig_with(persister: Option<Persister>) -> Rig {
    let outbox = Arc::new(Outbox::default());
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let c = clock.clone();
    let cfg = Config {
        ip_per_minute: 10_000,
        ..Config::default()
    };
    let mut st = AppState::with_clock(
        cfg,
        Arc::new(MockVault),
        outbox.clone(),
        Box::new(move || c.load(Ordering::SeqCst)),
    )
    .with_oauth(OAuth::new([7u8; 32], ISS, AUD));
    if let Some(p) = persister {
        st = st.with_persistence(p, Snapshot::default());
    }
    let app = router(Arc::new(st));
    send(
        &app,
        json_post(
            "/v1/auth/request",
            json!({"email":"a@example.com"}),
            None,
            true,
        ),
    )
    .await;
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let res = app
        .clone()
        .oneshot(json_post(
            "/v1/auth/verify",
            json!({"token": token}),
            None,
            true,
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
    let (_, reg) = send(
        &app,
        json_post(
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

/// Run authorize and consent; returns a fresh one-time code.
async fn code(r: &Rig) -> String {
    let enc = |s: &str| form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    let url = format!("/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&code_challenge={CHALLENGE}&code_challenge_method=S256", enc(&r.client_id), enc(CB));
    let res = r
        .app
        .clone()
        .oneshot(Request::get(url).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let loc = res.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_string();
    let request = loc.split("request=").nth(1).unwrap();
    let (_, out) = send(
        &r.app,
        json_post(
            "/v1/oauth/consent",
            json!({"request": request, "approve": true}),
            Some(&r.cookie),
            true,
        ),
    )
    .await;
    let redirect = out["redirect"].as_str().unwrap();
    let (_, q) = redirect.split_once('?').unwrap();
    form_urlencoded::parse(q.as_bytes())
        .find(|(k, _)| k == "code")
        .unwrap()
        .1
        .into_owned()
}

async fn exchange(
    r: &Rig,
    code: &str,
    verifier: &str,
    redirect: &str,
    client: &str,
) -> (StatusCode, Value) {
    send(
        &r.app,
        form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
            ("client_id", client),
        ]),
    )
    .await
}

async fn refresh(r: &Rig, token: &str) -> (StatusCode, Value) {
    send(
        &r.app,
        form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", token),
            ("client_id", &r.client_id),
        ]),
    )
    .await
}

#[tokio::test]
async fn code_exchange_yields_a_verifiable_access_token_and_a_refresh_token() {
    let r = rig().await;
    let c = code(&r).await;
    let (s, t) = exchange(&r, &c, VERIFIER, CB, &r.client_id).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            t["token_type"].as_str(),
            t["expires_in"].as_u64(),
            t["scope"].as_str()
        ),
        (Some("Bearer"), Some(900), Some("play"))
    );
    let claims = OAuth::new([7u8; 32], ISS, AUD)
        .verify_access_token(t["access_token"].as_str().unwrap(), 1_000_001)
        .unwrap();
    assert_eq!(claims["aud"], AUD);
    assert!(claims["sub"].as_str().unwrap().starts_with("p_"));
    assert_eq!(claims["client_id"], r.client_id.as_str());
}

#[tokio::test]
async fn bad_verifier_redirect_client_or_expired_code_are_refused_and_the_code_is_spent() {
    let r = rig().await;
    let other = {
        let (_, reg) = send(
            &r.app,
            json_post(
                "/oauth/register",
                json!({"redirect_uris":[CB]}),
                None,
                false,
            ),
        )
        .await;
        reg["client_id"].as_str().unwrap().to_string()
    };
    for (verifier, redirect, client) in [
        ("x".repeat(43), CB.to_string(), r.client_id.clone()),
        (
            VERIFIER.into(),
            "https://evil.example/cb".into(),
            r.client_id.clone(),
        ),
        (VERIFIER.into(), CB.into(), other),
    ] {
        let c = code(&r).await;
        assert_eq!(
            exchange(&r, &c, &verifier, &redirect, &client).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            exchange(&r, &c, VERIFIER, CB, &r.client_id).await.0,
            StatusCode::BAD_REQUEST,
            "a failed attempt still spends the code"
        );
    }
    let c = code(&r).await;
    r.clock.fetch_add(61, Ordering::SeqCst);
    assert_eq!(
        exchange(&r, &c, VERIFIER, CB, &r.client_id).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn replaying_a_code_revokes_the_tokens_it_produced() {
    let r = rig().await;
    let c = code(&r).await;
    let (_, t) = exchange(&r, &c, VERIFIER, CB, &r.client_id).await;
    assert_eq!(
        exchange(&r, &c, VERIFIER, CB, &r.client_id).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        refresh(&r, t["refresh_token"].as_str().unwrap()).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn refresh_rotates_and_reuse_revokes_the_whole_family() {
    let r = rig().await;
    let c = code(&r).await;
    let (_, t0) = exchange(&r, &c, VERIFIER, CB, &r.client_id).await;
    let r0 = t0["refresh_token"].as_str().unwrap();
    let (s, t1) = refresh(&r, r0).await;
    assert_eq!(s, StatusCode::OK);
    let r1 = t1["refresh_token"].as_str().unwrap();
    assert_ne!(r0, r1);
    let (s, t2) = refresh(&r, r1).await;
    assert_eq!(s, StatusCode::OK);
    // A stolen, already-used token is replayed: it fails and kills the live one too.
    assert_eq!(refresh(&r, r0).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        refresh(&r, t2["refresh_token"].as_str().unwrap()).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn refresh_checks_client_scope_and_lifetime() {
    let r = rig().await;
    let c = code(&r).await;
    let (_, t) = exchange(&r, &c, VERIFIER, CB, &r.client_id).await;
    let rt = t["refresh_token"].as_str().unwrap().to_string();
    let wrong_client = send(
        &r.app,
        form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &rt),
            ("client_id", "nope"),
        ]),
    )
    .await;
    assert_eq!(wrong_client.0, StatusCode::BAD_REQUEST);
    let wide = send(
        &r.app,
        form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &rt),
            ("client_id", &r.client_id),
            ("scope", "admin"),
        ]),
    )
    .await;
    assert_eq!(wide.1["error"], "invalid_scope");
    r.clock.fetch_add(30 * 24 * 3600 + 1, Ordering::SeqCst);
    assert_eq!(refresh(&r, &rt).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn malformed_token_requests() {
    let r = rig().await;
    assert_eq!(
        send(
            &r.app,
            form(&[("grant_type", "password"), ("username", "a")])
        )
        .await
        .1["error"],
        "unsupported_grant_type"
    );
    assert_eq!(send(&r.app, form(&[])).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        send(
            &r.app,
            form(&[("grant_type", "authorization_code"), ("code", "x")])
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let as_json = Request::post("/oauth/token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(
        send(&r.app, as_json).await.0,
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
}

#[derive(Clone, Default)]
struct Recorder(Arc<std::sync::Mutex<Vec<Op>>>);

impl Backend for Recorder {
    fn apply(&mut self, op: Op) -> Result<(), String> {
        self.0.lock().unwrap().push(op);
        Ok(())
    }
}

#[tokio::test]
async fn grants_are_queued_and_survive_a_restart() {
    let rec = Recorder::default();
    let p = Persister::spawn(rec.clone());
    let r = rig_with(Some(p)).await;
    let c = code(&r).await;
    let (_, t1) = exchange(&r, &c, VERIFIER, CB, &r.client_id).await;
    let old = t1["refresh_token"].as_str().unwrap().to_string();
    let (_, t2) = refresh(&r, &old).await;
    let newest = t2["refresh_token"].as_str().unwrap().to_string();
    // Flush by building the snapshot only after the writer has drained.
    for _ in 0..50 {
        if rec.0.lock().unwrap().len() >= 5 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let mut snap = Grant::default();
    for op in rec.0.lock().unwrap().iter().cloned() {
        match op {
            Op::PutFamily(id, player, client, exp) => snap.families.push((id, player, client, exp)),
            Op::PutRefresh(h, fam, exp) => snap.refresh.push((h, fam, false, exp)),
            Op::UseRefresh(h) => {
                for x in snap.refresh.iter_mut().filter(|x| x.0 == h) {
                    x.2 = true;
                }
            }
            _ => {}
        }
    }
    assert_eq!((snap.families.len(), snap.refresh.len()), (1, 2));

    // A new process loads it: the newest token works, the spent one revokes the family.
    let boot = |snap: Grant| {
        let st = AppState::with_clock(
            Config {
                ip_per_minute: 10_000,
                ..Config::default()
            },
            Arc::new(MockVault),
            Arc::new(Outbox::default()),
            Box::new(|| 1_000_100),
        )
        .with_oauth(OAuth::new([7u8; 32], ISS, AUD))
        .with_persistence(
            Persister::spawn(Recorder::default()),
            Snapshot {
                grants: snap,
                ..Default::default()
            },
        );
        router(Arc::new(st))
    };
    let clone = |g: &Grant| Grant {
        families: g.families.clone(),
        refresh: g.refresh.clone(),
    };
    let fresh = Rig {
        app: boot(clone(&snap)),
        ..r_stub(&r)
    };
    assert_eq!(refresh(&fresh, &newest).await.0, StatusCode::OK);
    let fresh = Rig {
        app: boot(clone(&snap)),
        ..r_stub(&r)
    };
    assert_eq!(refresh(&fresh, &old).await.0, StatusCode::BAD_REQUEST);
}

fn r_stub(r: &Rig) -> Rig {
    Rig {
        app: r.app.clone(),
        cookie: r.cookie.clone(),
        client_id: r.client_id.clone(),
        clock: r.clock.clone(),
    }
}
