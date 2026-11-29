//! Public HTTP edge for Mandate of Earth (workstream G).
//!
//! Every request is treated as hostile: bodies are size-capped and strictly parsed, state-changing calls need a
//! trusted `Origin`, secrets are stored only as hashes, and responses never reveal whether an email has an account.

mod agent;
mod authz;
pub mod cloudflare;
mod lobby;
pub mod mailer;
pub mod oauth;
mod owner;
mod passkey;
pub mod persist;
pub mod pg;
pub mod ratelimit;
mod social;
mod spectate;
mod sse;
pub mod store;
mod summary;
pub mod token;
pub mod validate;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use mandate_types::services::{MatchService, PiiVault};
use mandate_types::PlayerId;
use ratelimit::{RateLimiter, Verdict};
use serde::Deserialize;
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use store::Store;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;

/// Cookie name. The `__Host-` prefix forces `Secure`, `Path=/` and no `Domain`.
pub const SESSION_COOKIE: &str = "__Host-mandate_session";

/// Sends sign-in links. The real implementation lives with deploy; tests use [`Outbox`].
pub trait Mailer: Send + Sync {
    /// Deliver a sign-in token to `to`. Implementations must never log the token.
    fn send_login(&self, to: &str, token: &str);
    /// Deliver the link and a 6-digit code that can be typed instead. The default sends the link only.
    fn send_login_code(&self, to: &str, token: &str, _code: &str) {
        self.send_login(to, token);
    }
}

/// Test mailer that remembers what it was asked to send.
#[derive(Default)]
pub struct Outbox(pub Mutex<Vec<(String, String)>>, pub Mutex<Vec<String>>);

impl Mailer for Outbox {
    fn send_login(&self, to: &str, token: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((to.into(), token.into()));
    }
    fn send_login_code(&self, to: &str, token: &str, code: &str) {
        self.send_login(to, token);
        self.1
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(code.into());
    }
}

/// Gateway settings.
#[derive(Clone)]
pub struct Config {
    /// Origins allowed to make state-changing calls, e.g. `https://mandateofearth.com`.
    pub allowed_origins: Vec<String>,
    /// Header carrying the real client IP behind a trusted proxy (e.g. `cf-connecting-ip`). Unset: use the socket.
    pub client_ip_header: Option<String>,
    /// Behind Cloudflare and then a proxy that sets `client_ip_header`: when that header holds a Cloudflare
    /// address, the visitor is in `CF-Connecting-IP`; otherwise `CF-Connecting-IP` is ignored (it could be forged).
    pub behind_cloudflare: bool,
    /// The public site origin, used to build room invite links.
    pub site_url: String,
    /// Login token lifetime in seconds.
    pub token_ttl: u64,
    /// Session lifetime in seconds.
    pub session_ttl: u64,
    /// Max requests per client IP per minute, all routes.
    pub ip_per_minute: u32,
    /// Open event streams allowed per player.
    pub sse_per_player: usize,
    /// How often a stream checks the match for new events, in milliseconds.
    pub sse_poll_ms: u64,
    /// A stream ends after this many seconds; the browser reconnects with `Last-Event-ID`.
    pub sse_max_secs: u64,
    /// WebAuthn relying-party id: the site's registrable domain.
    pub rp_id: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            allowed_origins: vec!["https://mandateofearth.com".into()],
            client_ip_header: None,
            behind_cloudflare: false,
            site_url: "https://mandateofearth.com".into(),
            token_ttl: 15 * 60,
            session_ttl: 7 * 24 * 3600,
            ip_per_minute: 120,
            sse_per_player: 3,
            sse_poll_ms: 1000,
            sse_max_secs: 900,
            rp_id: "mandateofearth.com".into(),
        }
    }
}

/// Shared handler state.
pub struct AppState {
    cfg: Config,
    vault: Arc<dyn PiiVault + Send + Sync>,
    mailer: Arc<dyn Mailer>,
    store: Store,
    limiter: RateLimiter,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    matches: Option<Arc<dyn MatchService + Send + Sync>>,
    streams: sse::Streams,
    lobby: lobby::Lobby,
    summaries: summary::Summaries,
    passkeys: passkey::Passkeys,
    oauth: Option<Arc<oauth::OAuth>>,
    codes: authz::Codes,
    grants: token::Grants,
    persister: Option<persist::Persister>,
    social: Option<Arc<mandate_social_gateway::SocialService>>,
    on_signup: Option<SignupHook>,
    world: Option<Arc<dyn mandate_types::services::WorldStore + Send + Sync>>,
}

/// Called once with each new player, right after their first email sign-in creates the account.
pub type SignupHook = Arc<dyn Fn(&PlayerId) + Send + Sync>;

impl AppState {
    /// State using the wall clock.
    pub fn new(
        cfg: Config,
        vault: Arc<dyn PiiVault + Send + Sync>,
        mailer: Arc<dyn Mailer>,
    ) -> Self {
        let clock = || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        };
        Self::with_clock(cfg, vault, mailer, Box::new(clock))
    }

    /// State with an injected clock (unix seconds), for tests.
    pub fn with_clock(
        cfg: Config,
        vault: Arc<dyn PiiVault + Send + Sync>,
        mailer: Arc<dyn Mailer>,
        clock: Box<dyn Fn() -> u64 + Send + Sync>,
    ) -> Self {
        Self {
            cfg,
            vault,
            mailer,
            store: Store::new(100_000),
            limiter: RateLimiter::new(1 << 16),
            clock,
            matches: None,
            streams: Default::default(),
            lobby: Default::default(),
            summaries: Default::default(),
            passkeys: Default::default(),
            oauth: None,
            codes: Default::default(),
            grants: Default::default(),
            persister: None,
            social: None,
            on_signup: None,
            world: None,
        }
    }

    /// Load saved state and queue every later change to `persister` (see [`persist`]).
    pub fn with_persistence(
        mut self,
        persister: persist::Persister,
        snapshot: pg::Snapshot,
    ) -> Self {
        for (id, player, exp) in snapshot.sessions {
            self.store.restore_session(id, PlayerId::new(player), exp);
        }
        for (id, player, key, count) in snapshot.passkeys {
            if !self.passkeys.restore(id, player, &key, count) {
                eprintln!("persist: skipped an unreadable passkey");
            }
        }
        self.grants.restore(&snapshot.grants);
        self.persister = Some(persister);
        self
    }

    /// Write everything queued so far and stop the writer. Call after the server stops.
    pub fn shutdown_persistence(self) {
        if let Some(p) = self.persister {
            p.shutdown();
        }
    }

    pub(crate) fn persist(&self, op: persist::Op) {
        if let Some(p) = &self.persister {
            p.send(op);
        }
    }

    /// Turn on the OAuth authorization server for the MCP connector.
    pub fn with_oauth(mut self, o: oauth::OAuth) -> Self {
        self.oauth = Some(Arc::new(o));
        self
    }

    /// Keep players' agent names and looks in this world store.
    pub fn with_world(
        mut self,
        w: Arc<dyn mandate_types::services::WorldStore + Send + Sync>,
    ) -> Self {
        self.world = Some(w);
        self
    }

    /// Attach the match service that feeds `/v1/matches/{id}/events`.
    pub fn with_matches(mut self, m: Arc<dyn MatchService + Send + Sync>) -> Self {
        self.matches = Some(m);
        self
    }

    /// Turn on the share routes (`/v1/share/*`).
    pub fn with_social(mut self, s: Arc<mandate_social_gateway::SocialService>) -> Self {
        self.social = Some(s);
        self
    }

    /// Call `hook` for every new account (the admin console counts sign-ups with it).
    pub fn with_signup_hook(mut self, hook: SignupHook) -> Self {
        self.on_signup = Some(hook);
        self
    }

    /// The signed-in player of a request's session cookie, if the session is live.
    pub fn session_player(&self, h: &HeaderMap) -> Option<PlayerId> {
        authed(self, h).ok().map(|(_, p)| p)
    }

    /// The client address the gateway would rate-limit (trusted proxy header, IPv6 as its /64).
    pub fn client_ip(&self, h: &HeaderMap, peer: Option<SocketAddr>) -> IpAddr {
        client_ip(&self.cfg, h, peer.map(ConnectInfo).as_ref())
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ClientIp(IpAddr);

pub(crate) struct ApiError(StatusCode, &'static str, Option<u64>);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut r = (self.0, Json(json!({ "error": self.1 }))).into_response();
        if let Some(s) = self.2 {
            r.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(s));
        }
        r
    }
}

pub(crate) const BAD_REQUEST: ApiError = ApiError(StatusCode::BAD_REQUEST, "bad_request", None);
pub(crate) const UNAUTHORIZED: ApiError = ApiError(StatusCode::UNAUTHORIZED, "unauthorized", None);
pub(crate) const BUSY: ApiError = ApiError(StatusCode::SERVICE_UNAVAILABLE, "busy", None);

pub(crate) fn limited(st: &AppState, key: String, limit: u32, window: u64) -> Result<(), ApiError> {
    match st.limiter.check(&key, limit, window, st.now()) {
        Verdict::Allow => Ok(()),
        Verdict::Deny { retry_after } => Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            Some(retry_after),
        )),
    }
}

/// Build the router. Serve it with `into_make_service_with_connect_info::<SocketAddr>()`, see [`serve`].
pub fn router(state: Arc<AppState>) -> Router {
    let hdr = |n: &'static str, v: &'static str| {
        SetResponseHeaderLayer::overriding(HeaderName::from_static(n), HeaderValue::from_static(v))
    };
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/auth/request", post(auth_request))
        .route("/v1/auth/verify", post(auth_verify))
        .route("/v1/auth/verify-code", post(auth_verify_code))
        .route("/v1/auth/logout", post(auth_logout))
        .route("/v1/me", get(me))
        .route("/v1/me/agent", post(agent::set))
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::metadata),
        )
        .route("/.well-known/jwks.json", get(oauth::jwks))
        .route("/oauth/register", post(oauth::register))
        .route("/oauth/authorize", get(authz::authorize))
        .route("/oauth/token", post(token::token))
        .route("/v1/oauth/request", get(authz::request_info))
        .route("/v1/oauth/consent", post(authz::consent))
        .route("/v1/passkeys/register/begin", post(passkey::register_begin))
        .route(
            "/v1/passkeys/register/finish",
            post(passkey::register_finish),
        )
        .route("/v1/auth/passkey/begin", post(passkey::login_begin))
        .route("/v1/auth/passkey/finish", post(passkey::login_finish))
        .route("/v1/matches/{id}/events", get(sse::events))
        .route("/v1/matches/{id}/spectate", get(spectate::spectate))
        .route("/v1/matches/{id}/summary", get(summary::summary))
        .route("/v1/matches/{id}/owner", get(owner::view))
        .route("/v1/matches/{id}/directive", post(owner::directive))
        .route("/v1/rooms", get(lobby::rooms))
        .route("/v1/rooms/events", get(lobby::rooms_events))
        .route("/v1/rooms/private", post(lobby::create))
        .route("/v1/rooms/private/start", post(lobby::start))
        .route("/v1/r/{code}", get(lobby::room_by_code))
        .route("/v1/r/{code}/events", get(lobby::room_events))
        .route("/v1/matches/live", get(lobby::live))
        .route("/v1/matches/recent", get(lobby::recent))
        .route("/v1/share/draft", post(social::draft))
        .route("/v1/share/approve", post(social::approve))
        .route("/v1/share/reject", post(social::reject))
        .route("/v1/share/post", post(social::post))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .layer(DefaultBodyLimit::max(4 * 1024))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(10),
        ))
        .layer(hdr("x-content-type-options", "nosniff"))
        .layer(hdr("x-frame-options", "DENY"))
        .layer(hdr("referrer-policy", "no-referrer"))
        .layer(hdr("cache-control", "no-store"))
        .layer(hdr("cross-origin-resource-policy", "same-origin"))
        .layer(hdr(
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'",
        ))
        .layer(hdr(
            "strict-transport-security",
            "max-age=63072000; includeSubDomains; preload",
        ))
        .with_state(state)
}

/// Serve the gateway on `listener` until SIGTERM or Ctrl-C, then finish in-flight requests (Kamal stops with SIGTERM).
pub async fn serve(listener: tokio::net::TcpListener, app: Router) -> std::io::Result<()> {
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = async { match term.as_mut() { Some(t) => { t.recv().await; } None => std::future::pending().await } } => {}
            }
        })
        .await
}

/// Per-request guard: resolve client IP, enforce the global per-IP limit and the `Origin` check on writes.
async fn guard(State(st): State<Arc<AppState>>, mut req: Request, next: Next) -> Response {
    let ip = client_ip(
        &st.cfg,
        req.headers(),
        req.extensions().get::<ConnectInfo<SocketAddr>>(),
    );
    if let Err(e) = limited(&st, format!("ip:{ip}"), st.cfg.ip_per_minute, 60) {
        return e.into_response();
    }
    // `/oauth/*` is called server to server (no cookies, so nothing for a forged cross-site request to ride on).
    let cookieless = req.uri().path().starts_with("/oauth/");
    if !cookieless && !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        let ok = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|o| o.to_str().ok())
            .is_some_and(|o| st.cfg.allowed_origins.iter().any(|a| a == o));
        if !ok {
            return ApiError(StatusCode::FORBIDDEN, "bad_origin", None).into_response();
        }
    }
    req.extensions_mut().insert(ClientIp(ip));
    next.run(req).await
}

fn client_ip(cfg: &Config, h: &HeaderMap, ci: Option<&ConnectInfo<SocketAddr>>) -> IpAddr {
    let from_header = cfg
        .client_ip_header
        .as_deref()
        .and_then(|n| h.get(n))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<IpAddr>().ok());
    let from_header = match from_header {
        Some(hop) if cfg.behind_cloudflare && cloudflare::is_cloudflare(hop) => h
            .get("cf-connecting-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<IpAddr>().ok())
            .or(Some(hop)),
        other => other,
    };
    let ip = from_header
        .or(ci.map(|c| c.0.ip()))
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    prefix(ip)
}

/// The unit one client controls: an IPv4 address, or an IPv6 /64 (one subscriber holds 2^64 addresses).
fn prefix(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & !0u128 << 64)),
        v4 => v4,
    }
}

#[cfg(test)]
mod prefix_tests {
    use super::{client_ip, prefix, Config};
    use axum::http::HeaderMap;
    use std::net::IpAddr;

    fn ip(cf: bool, xff: &str, cfip: Option<&str>) -> IpAddr {
        let cfg = Config {
            client_ip_header: Some("x-forwarded-for".into()),
            behind_cloudflare: cf,
            ..Config::default()
        };
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", xff.parse().unwrap());
        if let Some(c) = cfip {
            h.insert("cf-connecting-ip", c.parse().unwrap());
        }
        client_ip(&cfg, &h, None)
    }

    #[test]
    fn cf_connecting_ip_is_trusted_only_when_the_hop_is_cloudflare() {
        let want = |s: &str| s.parse::<IpAddr>().unwrap();
        // Hop is Cloudflare: the visitor is in CF-Connecting-IP.
        assert_eq!(
            ip(true, "172.69.1.1", Some("203.0.113.7")),
            want("203.0.113.7")
        );
        // Hop is not Cloudflare: a forged CF-Connecting-IP is ignored.
        assert_eq!(
            ip(true, "198.51.100.4", Some("203.0.113.7")),
            want("198.51.100.4")
        );
        // Switch off: never read it.
        assert_eq!(
            ip(false, "172.69.1.1", Some("203.0.113.7")),
            want("172.69.1.1")
        );
        // Cloudflare hop with a missing or garbage visitor header falls back to the hop.
        assert_eq!(ip(true, "172.69.1.1", None), want("172.69.1.1"));
        assert_eq!(ip(true, "172.69.1.1", Some("nope")), want("172.69.1.1"));
    }

    #[test]
    fn ipv6_collapses_to_its_64_and_mapped_v4_stays_v4() {
        let a = prefix("2001:db8:1:2:aaaa:bbbb:cccc:dddd".parse().unwrap());
        let b = prefix("2001:db8:1:2::1".parse().unwrap());
        assert_eq!(a, b);
        assert_ne!(a, prefix("2001:db8:1:3::1".parse().unwrap()));
        assert_eq!(
            prefix("::ffff:192.0.2.9".parse().unwrap()),
            "192.0.2.9".parse::<std::net::IpAddr>().unwrap()
        );
    }
}

pub(crate) fn json_body<T: serde::de::DeserializeOwned>(
    h: &HeaderMap,
    body: &Bytes,
) -> Result<T, ApiError> {
    let ct = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !ct.starts_with("application/json") {
        return Err(ApiError(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            None,
        ));
    }
    serde_json::from_slice(body).map_err(|_| BAD_REQUEST)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmailBody {
    email: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenBody {
    token: String,
}

/// Ask for a sign-in link. The answer is identical whether or not the email is known or even deliverable.
async fn auth_request(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    h: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let b: EmailBody = json_body(&h, &body)?;
    let email = validate::email(&b.email).ok_or(BAD_REQUEST)?;
    limited(&st, format!("login-ip:{ip}"), 10, 900)?;
    limited(&st, format!("login-email:{}", hex(&sha(&email))), 3, 900)?;
    let (token, request, code) = st
        .store
        .issue_login(&email, st.cfg.token_ttl, st.now())
        .map_err(|_| BUSY)?;
    let mailer = st.mailer.clone();
    blocking(move || mailer.send_login_code(&email, &token, &code)).await?;
    // `request` is the handle for typing the emailed code in this browser (`/v1/auth/verify-code`); it is
    // useless without the code, which only the inbox sees. Every valid address gets one, so it reveals nothing.
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "status": "sent", "request": request })),
    ))
}

/// Trade a sign-in token for a session cookie. Creates the account on first sign-in.
async fn auth_verify(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let b: TokenBody = json_body(&h, &body)?;
    limited(&st, format!("verify-ip:{ip}"), 20, 900)?;
    if !validate::token_shape(&b.token) {
        return Err(UNAUTHORIZED);
    }
    let email = st
        .store
        .consume_token(&b.token, st.now())
        .ok_or(UNAUTHORIZED)?;
    sign_in_email(&st, email).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CodeBody {
    request: String,
    code: String,
}

/// `POST /v1/auth/verify-code`: sign in with the request handle and the 6-digit code from the email.
async fn auth_verify_code(
    State(st): State<Arc<AppState>>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let b: CodeBody = json_body(&h, &body)?;
    limited(&st, format!("code-ip:{ip}"), 30, 900)?;
    if !validate::token_shape(&b.request) || !validate::code_shape(&b.code) {
        return Err(UNAUTHORIZED);
    }
    let email = st
        .store
        .consume_code(&b.request, &b.code, st.now())
        .ok_or(UNAUTHORIZED)?;
    sign_in_email(&st, email).await
}

/// Find or create the player behind a verified address and start their session.
async fn sign_in_email(st: &Arc<AppState>, email: String) -> Result<Response, ApiError> {
    let vault = st.vault.clone();
    let hook = st.on_signup.clone();
    let player = blocking(move || match vault.find_by_email(&email) {
        Ok(Some(p)) => Ok(p),
        Ok(None) => {
            let p = PlayerId::new(format!("p_{}", &store::random_secret()[..22]));
            vault.store_email(&p, &email)?;
            if let Some(h) = hook {
                h(&p);
            }
            Ok(p)
        }
        Err(e) => Err(e),
    })
    .await?
    .map_err(|_| internal())?;
    start_session(st, &player)
}
/// Open a session for `player` and answer with its cookie.
pub(crate) fn start_session(st: &AppState, player: &PlayerId) -> Result<Response, ApiError> {
    let session = st
        .store
        .create_session(player, st.cfg.session_ttl, st.now())
        .map_err(|_| BUSY)?;
    st.persist(persist::Op::PutSession(
        store::hash(&session),
        player.0.clone(),
        st.now() + st.cfg.session_ttl,
    ));
    let cookie = format!(
        "{SESSION_COOKIE}={session}; Max-Age={}; Path=/; Secure; HttpOnly; SameSite=Strict",
        st.cfg.session_ttl
    );
    let mut r = Json(json!({ "player": player })).into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|_| internal())?,
    );
    Ok(r)
}

/// Run a blocking call (vault or mail provider over HTTP) off the async workers.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f).await.map_err(|_| internal())
}

pub(crate) fn internal() -> ApiError {
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal", None)
}

fn session_secret(h: &HeaderMap) -> Option<&str> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == SESSION_COOKIE)
        .map(|(_, v)| v)
        .filter(|v| validate::token_shape(v))
}

pub(crate) fn authed(st: &AppState, h: &HeaderMap) -> Result<(String, PlayerId), ApiError> {
    let s = session_secret(h).ok_or(UNAUTHORIZED)?;
    let p = st.store.session(s, st.now()).ok_or(UNAUTHORIZED)?;
    Ok((s.to_string(), p))
}

async fn me(
    State(st): State<Arc<AppState>>,
    h: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (_, p) = authed(&st, &h)?;
    let agent = match st.world.clone() {
        Some(w) => {
            let q = p.clone();
            blocking(move || agent::agent_of(&w, &q))
                .await?
                .unwrap_or(serde_json::Value::Null)
        }
        None => serde_json::Value::Null,
    };
    Ok(Json(json!({ "player": p, "agent": agent })))
}

async fn auth_logout(State(st): State<Arc<AppState>>, h: HeaderMap) -> Result<Response, ApiError> {
    let (s, _) = authed(&st, &h)?;
    st.store.revoke(&s);
    st.persist(persist::Op::DelSession(store::hash(&s)));
    let clear = format!("{SESSION_COOKIE}=; Max-Age=0; Path=/; Secure; HttpOnly; SameSite=Strict");
    let mut r = StatusCode::NO_CONTENT.into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&clear).map_err(|_| internal())?,
    );
    Ok(r)
}

fn sha(s: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).into()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
