//! The admin console (`/v1/admin/`): operator metrics for Mike.
//!
//! Every route sits behind [`gate`], on the server: a live session cookie from
//! the normal email sign-in whose player is one of the admin emails
//! (`MOE_ADMIN_EMAILS`, a deploy secret). Anyone else, signed in or not, gets
//! the same bare 404 as an unknown path, so the console's existence leaks
//! nothing. The emails are resolved to player ids through the pii-vault's blind
//! index; the console itself only ever shows pseudonymous ids and aggregates.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use mandate_api_gateway::ratelimit::{RateLimiter, Verdict};
use mandate_api_gateway::AppState;
use mandate_types::services::PiiVault;
use mandate_types::PlayerId;
use serde_json::{json, Value};

/// Requests per client address per minute on admin routes (the console polls every 30 s).
const PER_MINUTE: u32 = 60;
/// Fewest seconds between vault lookups of the admin emails while an unknown player knocks.
const RESOLVE_EVERY: Duration = Duration::from_secs(60);

/// Who is an admin: the seeded emails, resolved lazily to player ids.
pub struct Admins {
    emails: Vec<String>,
    vault: Arc<dyn PiiVault + Send + Sync>,
    known: Mutex<(HashSet<PlayerId>, Option<Instant>)>,
}

impl Admins {
    /// Admins from normalised emails (see [`crate::settings::admin_emails`]).
    pub fn new(emails: Vec<String>, vault: Arc<dyn PiiVault + Send + Sync>) -> Self {
        Self {
            emails,
            vault,
            known: Mutex::new((HashSet::new(), None)),
        }
    }

    /// Whether any admin is configured; with none the console is off.
    pub fn enabled(&self) -> bool {
        !self.emails.is_empty()
    }

    /// Forget when the emails were last looked up, so a new account is seen at once.
    pub fn refresh_soon(&self) {
        self.lock().1 = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (HashSet<PlayerId>, Option<Instant>)> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether `player` is an admin. Blocking (may call the vault): run off the async workers.
    pub fn check(&self, player: &PlayerId) -> bool {
        if !self.enabled() {
            return false;
        }
        {
            let mut k = self.lock();
            if k.0.contains(player) {
                return true;
            }
            if k.1.is_some_and(|t| t.elapsed() < RESOLVE_EVERY) {
                return false;
            }
            k.1 = Some(Instant::now());
        }
        let found: HashSet<PlayerId> = self
            .emails
            .iter()
            .filter_map(|e| self.vault.find_by_email(e).ok().flatten())
            .collect();
        let mut k = self.lock();
        k.0 = found;
        k.0.contains(player)
    }
}

/// State shared by the admin routes.
pub struct Console {
    /// The gateway, for its session check and client address rules.
    pub api: Arc<AppState>,
    /// Who may enter.
    pub admins: Arc<Admins>,
    /// Durable figures from Postgres, when the server has a database.
    pub insights: Option<Arc<crate::insights::Insights>>,
    /// The house fund, when house seats run on the model.
    pub house: Option<mandate_house_proxy::HouseProxy>,
    /// Live rooms.
    pub matches: Option<Arc<dyn mandate_types::services::MatchService + Send + Sync>>,
    limiter: RateLimiter,
    started: u64,
}

impl Console {
    /// A console for `admins`, checking sessions against `api`.
    pub fn new(api: Arc<AppState>, admins: Arc<Admins>) -> Self {
        Self {
            api,
            admins,
            insights: None,
            house: None,
            matches: None,
            limiter: RateLimiter::new(1 << 12),
            started: unix_now(),
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Exactly what an unknown path gets, so probing tells nothing.
fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Middleware on every admin route: rate limit, live session, admin player.
pub async fn gate(State(c): State<Arc<Console>>, req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0);
    let ip = c.api.client_ip(req.headers(), peer);
    if let Verdict::Deny { .. } =
        c.limiter
            .check(&format!("admin:{ip}"), PER_MINUTE, 60, unix_now())
    {
        return (StatusCode::TOO_MANY_REQUESTS, "Slow down").into_response();
    }
    let Some(player) = c.api.session_player(req.headers()) else {
        return not_found();
    };
    let admins = c.admins.clone();
    let ok = tokio::task::spawn_blocking(move || admins.check(&player))
        .await
        .unwrap_or(false);
    if !ok {
        crate::obs::line("admin", &[("outcome", &"denied")]);
        return not_found();
    }
    let mut res = next.run(req).await;
    harden(res.headers_mut());
    res
}

/// Strict headers for console responses: own-origin scripts and data, Google Fonts, no framing.
fn harden(h: &mut axum::http::HeaderMap) {
    let csp = "default-src 'none'; script-src 'self'; connect-src 'self'; img-src 'self' data:; \
               style-src 'self' https://fonts.googleapis.com; font-src https://fonts.gstatic.com; \
               base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    let set = |h: &mut axum::http::HeaderMap, k: &'static str, v: &'static str| {
        h.insert(HeaderName::from_static(k), HeaderValue::from_static(v));
    };
    set(h, "content-security-policy", csp);
    set(h, "x-content-type-options", "nosniff");
    set(h, "x-frame-options", "DENY");
    set(h, "referrer-policy", "no-referrer");
    set(h, "cache-control", "no-store");
    set(h, "x-robots-tag", "noindex, nofollow");
    set(h, "cross-origin-resource-policy", "same-origin");
    set(
        h,
        "strict-transport-security",
        "max-age=63072000; includeSubDomains; preload",
    );
}

/// `GET /v1/admin/api/metrics`: everything the console draws.
async fn metrics(State(c): State<Arc<Console>>) -> Json<Value> {
    let now = unix_now();
    let c2 = c.clone();
    let (durable, rooms) = tokio::task::spawn_blocking(move || {
        let durable = c2.insights.as_ref().map(|i| i.read(now));
        let rooms = c2.matches.as_ref().and_then(|m| m.rooms().ok());
        (durable, rooms)
    })
    .await
    .unwrap_or((None, None));
    let mut out = durable.unwrap_or_else(|| json!({}));
    out["generated_at"] = json!(now);
    out["server"] = json!({
        "build": mandate_match_server::log::BUILD,
        "started_at": c.started,
        "uptime_s": now.saturating_sub(c.started),
        "rss_mb": rss_mb(),
        "database": c.insights.is_some(),
    });
    out["spend"] = spend(c.house.as_ref());
    out["rooms"] = json!(rooms
        .unwrap_or_default()
        .iter()
        .map(|r| json!({
            "match_id": r.match_id.0, "country": r.country, "starts_at": r.starts_at,
            "seats": r.seats, "players": r.players,
        }))
        .collect::<Vec<_>>());
    out["live"] = crate::stats::snapshot();
    Json(out)
}

/// The house fund against its caps, in micro-dollars.
fn spend(house: Option<&mandate_house_proxy::HouseProxy>) -> Value {
    let cfg = mandate_house_proxy::Config::default();
    let Some(h) = house else {
        return json!({ "model": false, "total_cap": cfg.total_cap, "daily_cap": cfg.daily_cap });
    };
    let l = h.ledger();
    let r = l.report();
    json!({
        "model": true,
        "kill_switch": l.kill_switch(),
        "total_cap": cfg.total_cap,
        "daily_cap": cfg.daily_cap,
        "per_match_cap": cfg.per_match_cap,
        "total_spent": r.total_spent,
        "fund_remaining": r.fund_remaining,
        "day_spent": r.day_spent,
        "calls": r.calls,
        "cache_hit_percent": r.cache_hit_percent,
        "fallbacks": r.fallbacks,
    })
}

/// Resident memory of this process, from `/proc` (Linux only).
fn rss_mb() -> Value {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("VmRSS:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<f64>().ok())
        })
        .map_or(Value::Null, |kb| json!((kb / 102.4).round() / 10.0))
}

/// `GET /v1/admin/api/matches/{id}`: one finished match for the replay view.
async fn match_record(
    State(c): State<Arc<Console>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let Some(i) = c.insights.clone() else {
        return not_found();
    };
    if !mandate_api_gateway::validate::match_id(&id) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match tokio::task::spawn_blocking(move || i.match_record(&id)).await {
        Ok(Some(v)) => Json(v).into_response(),
        _ => not_found(),
    }
}

fn asset(kind: &'static str, body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, kind)], body).into_response()
}

/// `GET /v1/admin/`: the console page; its script and styles beside it.
async fn page() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_str!("../admin/console.html"),
    )
}

async fn script() -> Response {
    asset(
        "text/javascript; charset=utf-8",
        include_str!("../admin/console.js"),
    )
}

async fn styles() -> Response {
    asset(
        "text/css; charset=utf-8",
        include_str!("../admin/console.css"),
    )
}

/// The admin routes, every one behind [`gate`]. With no admin configured the
/// routes are not mounted at all.
pub fn router(c: Arc<Console>) -> Router {
    if !c.admins.enabled() {
        return Router::new();
    }
    Router::new()
        .route("/v1/admin", get(page))
        .route("/v1/admin/", get(page))
        .route("/v1/admin/console.js", get(script))
        .route("/v1/admin/console.css", get(styles))
        .route("/v1/admin/api/metrics", get(metrics))
        .route("/v1/admin/api/matches/{id}", get(match_record))
        .route_layer(axum::middleware::from_fn_with_state(c.clone(), gate))
        .with_state(c)
}
