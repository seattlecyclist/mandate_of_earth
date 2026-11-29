//! `moe-server`: the whole game in one process, wired with the real services.
//!
//! One listener serves the API gateway (`/v1/*`, `/oauth/*`, the OAuth
//! metadata and JWKS) and the MCP connector (`/mcp`). Both share one
//! [`MatchServer`], which also runs the house seats through the shared
//! [`HouseProxy`]. Personal data stays in the separate pii-vault service; this
//! process only holds a caller token for it. Configuration is environment
//! variables and secret files only (see `README.md`).

pub mod admin;
pub mod handover;
pub mod insights;
pub mod mail;
pub mod obs;
pub mod settings;
pub mod stats;
pub mod watch;

use std::collections::BTreeMap;
use std::sync::Arc;

use mandate_api_gateway::oauth::OAuth;
use mandate_api_gateway::persist::Persister;
use mandate_api_gateway::pg::PgBackend;
use mandate_api_gateway::{AppState, Mailer};
use mandate_engine::{Map, Tuning};
use mandate_house_proxy::operator::{self, OperatorConfig, OperatorServer};
use mandate_house_proxy::HouseProxy;
use mandate_match_server::house::{House, ProxyHouse, ScriptedHouse};
use mandate_match_server::log::Signer;
use mandate_match_server::server::{Config, MatchServer};
use mandate_mcp_gateway::auth::{require_token, AuthConfig};
use mandate_mcp_gateway::MoeServer;
use mandate_social_gateway::{
    AllowAll, Approvals, Clock, Gateway, Invites, MemoryGrants, SocialService, SystemClock,
};
use mandate_types::services::{FeedbackStore, MatchService, PiiVault};
use mandate_types::MapData;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

pub use settings::Settings;

/// Largest MCP request body. Every tool input is small and schema-capped.
const MCP_MAX_BODY: usize = 64 * 1024;

/// Everything built at startup, before the async runtime starts (the Postgres
/// clients are blocking and must connect outside it).
pub struct Game {
    /// The match server; tick it with [`MatchServer::run`].
    pub matches: MatchServer,
    /// API gateway state, shared by its routes.
    pub api: Arc<AppState>,
    /// The MCP handler, cloned per session.
    pub mcp: MoeServer,
    /// MCP token check: the in-process authorization server's keys.
    pub auth: Arc<AuthConfig>,
    /// Host headers `/mcp` accepts.
    pub mcp_hosts: Vec<String>,
    /// Operator surface for the house fund, kept alive while it runs.
    pub operator: Option<OperatorServer>,
    /// The admin console (`/v1/admin/`), off when no admin email is set.
    pub admin: Arc<admin::Console>,
    /// The house fund and its ledger file, reloaded when this process takes
    /// the matches over (the previous owner may have spent since startup).
    pub ledger: Option<(HouseProxy, std::path::PathBuf)>,
    /// Running matches are saved to Postgres and handed between processes
    /// ([`handover`]); `None` runs them in memory only.
    pub database_url: Option<String>,
}

impl Game {
    /// Load the house ledger file again, into the same proxy every seat uses.
    pub fn reload_ledger(&self) -> Result<(), String> {
        let Some((proxy, path)) = &self.ledger else {
            return Ok(());
        };
        if let Some(snap) =
            mandate_house_proxy::prod::load_snapshot(path).map_err(|e| e.to_string())?
        {
            // The ledger is shared by every clone, so this reaches every seat.
            let _ = proxy.clone().restore(snap);
        }
        Ok(())
    }
}

/// Load each country's map from `dir/<country>.json` (adapter output).
pub fn load_maps(dir: &str, countries: &[String]) -> Result<BTreeMap<String, Arc<Map>>, String> {
    let mut maps = BTreeMap::new();
    for c in countries {
        let path = format!("{dir}/{c}.json");
        let text = std::fs::read_to_string(&path).map_err(|e| format!("read {path}: {e}"))?;
        let data: MapData =
            serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e}"))?;
        maps.insert(
            c.clone(),
            Arc::new(Map::load(&data).map_err(|e| format!("{path}: {e}"))?),
        );
    }
    Ok(maps)
}

type HouseParts = (Arc<dyn House>, Option<OperatorServer>, Option<HouseProxy>);

fn house(s: &Settings) -> Result<HouseParts, String> {
    let Some(ledger) = &s.house_ledger else {
        eprintln!("moe-server: no house model key; house seats play scripted");
        return Ok((Arc::new(ScriptedHouse), None, None));
    };
    let proxy = house_proxy(ledger).map_err(|e| format!("house proxy: {e}"))?;
    let op = match OperatorConfig::from_env()? {
        Some(cfg) => Some(operator::serve(proxy.clone(), cfg).map_err(|e| e.to_string())?),
        None => None,
    };
    let logged = watch::LoggedHouse(Arc::new(ProxyHouse(proxy.clone())));
    Ok((Arc::new(logged), op, Some(proxy)))
}

/// [`HouseProxy::from_env`] with a metered backend, so `house` lines carry token counts.
fn house_proxy(ledger: &std::path::Path) -> Result<HouseProxy, String> {
    use mandate_house_proxy::{anthropic::AnthropicBackend, https::HttpsTransport, prod, ApiKey};
    let key = ApiKey::from_env(prod::KEY_VAR).map_err(|e| e.to_string())?;
    let backend = watch::Metered(Arc::new(AnthropicBackend::new(HttpsTransport::new(key))));
    let mut p = HouseProxy::new(mandate_house_proxy::Config::default(), Arc::new(backend));
    if let Some(snap) = prod::load_snapshot(ledger).map_err(|e| e.to_string())? {
        p = p.restore(snap);
    }
    Ok(p.persist_to(ledger.to_path_buf()))
}

/// Build the game from settings. Blocking: call before starting the runtime.
pub fn build(s: &Settings, mailer: Arc<dyn Mailer>) -> Result<Game, String> {
    let maps = load_maps(&s.maps_dir, &s.countries)?;
    let (house, operator, fund) = house(s)?;
    let mut cfg = Config {
        pace: s.pace,
        run_empty: s.run_empty,
        max_live: s.max_live,
        max_instant: s.max_instant,
        ..Config::default()
    };
    cfg.rooms.countries = s.countries.clone();
    cfg.rooms.interval_secs = s.room_interval_secs;
    cfg.rooms.join_wait_secs = s.join_wait_secs;
    cfg.rooms.private_wait_secs = s.private_wait_secs;
    let signer = Arc::new(Signer::from_hex(&s.log_key).map_err(|e| e.to_string())?);
    let mut matches = MatchServer::new(cfg, maps, Arc::new(Tuning::default()), house, signer);

    let vault: Arc<dyn PiiVault + Send + Sync> = Arc::new(s.vault()?);
    let admins = Arc::new(admin::Admins::new(s.admin_emails.clone(), vault.clone()));
    let insights = match (&s.database_url, admins.enabled()) {
        (Some(url), true) => Some(Arc::new(insights::Insights::connect(
            url,
            s.gateway.session_ttl,
        )?)),
        _ => None,
    };
    // The gateway calls this hook inside its blocking vault task (spawn_blocking),
    // so the synchronous Postgres insert never runs on an async worker.
    let (seen, log) = (admins.clone(), insights.clone());
    let mut api = AppState::new(s.gateway.clone(), vault.clone(), mailer).with_signup_hook(
        Arc::new(move |p| {
            seen.refresh_soon();
            if let Some(i) = &log {
                i.signed_up(&p.0, mandate_match_server::server::now());
            }
        }),
    );
    let mut feedback: Option<Arc<dyn FeedbackStore + Send + Sync>> = None;
    let mut world: Arc<dyn mandate_types::services::WorldStore + Send + Sync> =
        Arc::new(mandate_types::mocks::MemoryWorld::default());
    if let Some(url) = &s.database_url {
        world =
            Arc::new(mandate_mcp_gateway::world::PgWorld::connect(url).map_err(|e| e.to_string())?);
        let mut db = PgBackend::connect(url)?;
        let snapshot = db.load(mandate_match_server::server::now())?;
        api = api.with_persistence(Persister::spawn(db), snapshot);
        let logs = mandate_match_server::store::PgStore::connect(url).map_err(|e| e.to_string())?;
        // One connection for signed logs and live snapshots.
        let live =
            mandate_match_server::durable::PgLive::sharing(&logs).map_err(|e| e.to_string())?;
        matches = matches.with_store(Arc::new(logs));
        matches = matches.with_journal(mandate_match_server::durable::Journal::new(Arc::new(live)));
        let consent = format!("{}/feedback/consent", s.site);
        let fb = mandate_feedback::PgStore::connect(url, consent).map_err(|e| e.to_string())?;
        feedback = Some(Arc::new(fb));
    }
    let matches = matches.with_world(world.clone());
    let shared: Arc<dyn MatchService + Send + Sync> = Arc::new(matches.clone());
    let oauth = OAuth::from_seed_text(&s.oauth_seed, &s.site, &s.mcp_resource)?;
    let auth = Arc::new(AuthConfig {
        resource: s.mcp_resource.clone(),
        issuer: s.site.clone(),
        keys: AuthConfig::keys_from_jwks(&oauth.jwks().to_string())?,
    });
    api = api
        .with_oauth(oauth)
        .with_matches(shared.clone())
        .with_world(world.clone());

    let mut mcp = MoeServer::new()
        .with_matches(shared)
        .with_world(world)
        .with_state_key(&s.mcp_state_key)?;
    if let Some(dir) = &s.mcp_views {
        mcp =
            mcp.with_views(mandate_mcp_gateway::apps::Views::load(dir).map_err(|e| e.to_string())?);
    }
    if let Some(fb) = feedback {
        mcp = mcp.with_feedback(fb);
    }
    if let Some(key) = &s.invite_key {
        let social = social(s, key, vault)?;
        api = api.with_social(social.clone());
        mcp = mcp.with_social(social);
    }
    let api = Arc::new(api);
    let mut console = admin::Console::new(api.clone(), admins);
    console.insights = insights;
    console.house = fund.clone();
    let ledger = fund.zip(s.house_ledger.clone());
    console.matches = Some(Arc::new(matches.clone()));
    Ok(Game {
        matches,
        admin: Arc::new(console),
        api,
        mcp,
        auth,
        mcp_hosts: s.mcp_hosts.clone(),
        operator,
        ledger,
        database_url: s.database_url.clone(),
    })
}

fn social(
    s: &Settings,
    key: &str,
    vault: Arc<dyn PiiVault + Send + Sync>,
) -> Result<Arc<SocialService>, String> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let approvals = Arc::new(Approvals::new(
        Arc::new(MemoryGrants::default()),
        clock.clone(),
    ));
    let invites =
        Invites::new(key.as_bytes(), &s.site, clock.clone()).map_err(|e| e.to_string())?;
    Ok(Arc::new(SocialService::new(
        Gateway::new(approvals.clone(), vault),
        approvals,
        invites,
        Arc::new(AllowAll),
        clock,
    )))
}

/// The HTTP app: API gateway routes plus `/mcp` behind the token check.
pub fn router(g: &Game) -> axum::Router {
    let config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(g.mcp_hosts.clone())
        .with_max_request_body_bytes(MCP_MAX_BODY);
    let server = g.mcp.clone();
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let meta = g.auth.metadata();
    let shared: Arc<dyn MatchService + Send + Sync> = Arc::new(g.matches.clone());
    let mcp = axum::Router::new()
        .nest_service("/mcp", service)
        // Inside the token check, so the line can name the caller's seat.
        .layer(axum::middleware::from_fn_with_state(shared, obs::mcp))
        .layer(axum::middleware::from_fn_with_state(
            g.auth.clone(),
            require_token,
        ))
        .route(
            "/.well-known/oauth-protected-resource",
            axum::routing::get(move || async move { axum::Json(meta) }),
        );
    mandate_api_gateway::router(g.api.clone())
        .merge(mcp)
        .merge(admin::router(g.admin.clone()))
        .layer(axum::middleware::from_fn(obs::http))
}
