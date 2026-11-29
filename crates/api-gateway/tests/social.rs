//! Share routes: owner-only draft, approve, reject and post.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use mandate_api_gateway::{router, AppState, Config, Outbox};
use mandate_social_gateway::{
    AllowAll, Approvals, Clock, Gateway, Invites, ManualClock, MemoryGrants, MockPlatform,
    SocialService,
};
use mandate_types::mocks::MockVault;
use mandate_types::services::PiiVault;
use mandate_types::{PlayerId, Result};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

/// A vault where every player has a connected account.
struct Connected;
impl PiiVault for Connected {
    fn store_email(&self, p: &PlayerId, e: &str) -> Result<String> {
        MockVault.store_email(p, e)
    }
    fn find_by_email(&self, e: &str) -> Result<Option<PlayerId>> {
        MockVault.find_by_email(e)
    }
    fn email_of(&self, p: &PlayerId) -> Result<Option<String>> {
        MockVault.email_of(p)
    }
    fn store_social_token(&self, _: &PlayerId, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    fn social_token(&self, _: &PlayerId, _: &str) -> Result<Option<String>> {
        Ok(Some("oauth".into()))
    }
    fn forget_player(&self, _: &PlayerId) -> Result<u64> {
        Ok(0)
    }
}

struct Rig {
    app: axum::Router,
    cookie: String,
    mock: Arc<MockPlatform>,
}

fn req(path: &str, body: Value, cookie: Option<&str>) -> Request<Body> {
    let mut r = Request::post(path)
        .header(header::ORIGIN, "https://mandateofearth.com")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

async fn send(app: &axum::Router, r: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let s = res.status();
    let b = res.into_body().collect().await.unwrap().to_bytes();
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

async fn rig(enabled: bool) -> Rig {
    let clock = Arc::new(ManualClock::new(1_000));
    let c: Arc<dyn Clock> = clock;
    let approvals = Arc::new(Approvals::new(Arc::new(MemoryGrants::default()), c.clone()));
    let mock = Arc::new(MockPlatform::default());
    let gw =
        Gateway::new(approvals.clone(), Arc::new(Connected)).with_platform("bluesky", mock.clone());
    let invites = Invites::new(&[9u8; 32], "https://mandateofearth.com", c.clone()).unwrap();
    let svc = SocialService::new(gw, approvals, invites, Arc::new(AllowAll), c);
    let outbox = Arc::new(Outbox::default());
    let mut st = AppState::new(Config::default(), Arc::new(MockVault), outbox.clone());
    if enabled {
        st = st.with_social(Arc::new(svc));
    }
    let app = router(Arc::new(st));
    send(
        &app,
        req("/v1/auth/request", json!({"email":"a@example.com"}), None),
    )
    .await;
    let token = outbox.0.lock().unwrap()[0].1.clone();
    let res = app
        .clone()
        .oneshot(req("/v1/auth/verify", json!({"token": token}), None))
        .await
        .unwrap();
    let cookie = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    Rig { app, cookie, mock }
}

fn draft_body() -> Value {
    json!({"match_id":"m1","room":"r1","platform":"bluesky","intro":"Playing Mandate of Earth.","agent_line":"Come join."})
}

#[tokio::test]
async fn draft_approve_post_posts_exactly_the_approved_text() {
    let r = rig(true).await;
    let c = Some(r.cookie.as_str());
    let (s, d) = send(&r.app, req("/v1/share/draft", draft_body(), c)).await;
    assert_eq!(s, StatusCode::OK);
    let text = d["text"].as_str().unwrap();
    let link = d["invite_link"].as_str().unwrap();
    assert!(text.contains(link));
    let ap = json!({"platform":"bluesky","text":text,"invite_link":link});
    let (s, a) = send(&r.app, req("/v1/share/approve", ap, c)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(a["share"]["kind"], "open");
    let token = a["token"].as_str().unwrap();
    // Edited text does not match the approval.
    let bad = json!({"platform":"bluesky","text":format!("{text} !"),"token":token});
    assert_eq!(
        send(&r.app, req("/v1/share/post", bad, c)).await.0,
        StatusCode::FORBIDDEN
    );
    let (_, a) = send(
        &r.app,
        req(
            "/v1/share/approve",
            json!({"platform":"bluesky","text":text,"invite_link":link}),
            c,
        ),
    )
    .await;
    let ok = json!({"platform":"bluesky","text":text,"token":a["token"]});
    let (s, p) = send(&r.app, req("/v1/share/post", ok.clone(), c)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(p["url"].as_str().unwrap().starts_with("https://"));
    assert_eq!(r.mock.posted.lock().unwrap().len(), 1);
    // The token is single use.
    assert_eq!(
        send(&r.app, req("/v1/share/post", ok, c)).await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn every_route_needs_a_session_and_the_feature_flag() {
    let r = rig(true).await;
    for (path, body) in [
        ("/v1/share/draft", draft_body()),
        (
            "/v1/share/approve",
            json!({"platform":"bluesky","text":"x","invite_link":"y"}),
        ),
        ("/v1/share/reject", json!({})),
        (
            "/v1/share/post",
            json!({"platform":"bluesky","text":"x","token":"t"}),
        ),
    ] {
        assert_eq!(
            send(&r.app, req(path, body.clone(), None)).await.0,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
        let off = rig(false).await;
        assert_eq!(
            send(&off.app, req(path, body, Some(&off.cookie))).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[tokio::test]
async fn smuggled_links_unknown_fields_and_repeat_asks_are_refused() {
    let r = rig(true).await;
    let c = Some(r.cookie.as_str());
    let (_, d) = send(&r.app, req("/v1/share/draft", draft_body(), c)).await;
    let text = format!("{} http://evil.invalid", d["text"].as_str().unwrap());
    let ap = json!({"platform":"bluesky","text":text,"invite_link":d["invite_link"]});
    assert_eq!(
        send(&r.app, req("/v1/share/approve", ap, c)).await.0,
        StatusCode::BAD_REQUEST
    );
    let mut extra = draft_body();
    extra["admin"] = json!(true);
    assert_eq!(
        send(&r.app, req("/v1/share/draft", extra, c)).await.0,
        StatusCode::BAD_REQUEST
    );
    // A second ask for the same match is refused by the ask limits.
    let (s, e) = send(&r.app, req("/v1/share/draft", draft_body(), c)).await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("limit"))
    );
    assert_eq!(
        send(&r.app, req("/v1/share/reject", json!({}), c)).await.0,
        StatusCode::NO_CONTENT
    );
}
