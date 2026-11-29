//! Gateway server. Configured only from environment variables (see the table in README.md).

use mandate_api_gateway::mailer::{PostmarkMailer, ResendMailer};
use mandate_api_gateway::oauth::OAuth;
use mandate_api_gateway::persist::Persister;
use mandate_api_gateway::pg::PgBackend;
use mandate_api_gateway::{router, serve, AppState, Config};
use mandate_pii_vault::HttpVault;
use mandate_social_gateway::{
    AllowAll, Approvals, Clock, Gateway, Invites, MemoryGrants, SocialService, SystemClock,
};
use std::sync::Arc;

fn var(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}

fn secret_file(name: &str) -> Result<String, String> {
    let path = var(name)?;
    let s = std::fs::read_to_string(path).map_err(|_| format!("{name} is unreadable"))?;
    Ok(s.trim().to_string())
}

fn run() -> Result<(), String> {
    let mut cfg = Config::default();
    if let Ok(o) = var("GATEWAY_ALLOWED_ORIGINS") {
        cfg.allowed_origins = o.split(',').map(|s| s.trim().to_string()).collect();
    }
    if let Ok(r) = var("GATEWAY_RP_ID") {
        cfg.rp_id = r;
    }
    cfg.client_ip_header = var("GATEWAY_CLIENT_IP_HEADER").ok();
    cfg.site_url = var("GATEWAY_SITE_URL").unwrap_or(cfg.site_url);
    cfg.behind_cloudflare = var("GATEWAY_BEHIND_CLOUDFLARE").is_ok_and(|v| v == "1");
    let site = var("GATEWAY_SITE_URL").unwrap_or_else(|_| "https://mandateofearth.com".into());
    let bind = var("GATEWAY_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into());

    let vault = HttpVault::from_env().map_err(|e| e.to_string())?;
    let key = secret_file("MAIL_API_KEY_FILE")?;
    let from = var("MAIL_FROM")?;
    let mailer: Arc<dyn mandate_api_gateway::Mailer> =
        match var("MAIL_PROVIDER").as_deref().unwrap_or("postmark") {
            "postmark" => {
                let stream = var("MAIL_MESSAGE_STREAM").unwrap_or_else(|_| "outbound".into());
                Arc::new(PostmarkMailer::new(&key, &from, &stream, &site)?)
            }
            "resend" => Arc::new(ResendMailer::new(&key, &from, &site)?),
            _ => return Err("MAIL_PROVIDER must be postmark or resend".into()),
        };
    let mut state = AppState::new(cfg, Arc::new(vault), mailer);
    // With a database, sessions and passkeys survive restarts; without one they live in memory only.
    if std::env::var("DATABASE_URL_FILE").is_ok() {
        let mut db = PgBackend::connect(&secret_file("DATABASE_URL_FILE")?)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let snapshot = db.load(now)?;
        state = state.with_persistence(Persister::spawn(db), snapshot);
    }
    // Share routes are on only when an invite signing key is provided. No platform clients are registered yet,
    // so approving yields a share link; posting for a connected account needs a client per platform.
    if std::env::var("SOCIAL_INVITE_KEY_FILE").is_ok() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let approvals = Arc::new(Approvals::new(
            Arc::new(MemoryGrants::default()),
            clock.clone(),
        ));
        let vault = Arc::new(HttpVault::from_env().map_err(|e| e.to_string())?);
        let invites = Invites::new(
            secret_file("SOCIAL_INVITE_KEY_FILE")?.as_bytes(),
            &site,
            clock.clone(),
        )
        .map_err(|e| e.to_string())?;
        state = state.with_social(Arc::new(SocialService::new(
            Gateway::new(approvals.clone(), vault),
            approvals,
            invites,
            Arc::new(AllowAll),
            clock,
        )));
    }
    // The OAuth server for the MCP connector is on only when a signing key is provided.
    if std::env::var("OAUTH_SIGNING_KEY_FILE").is_ok() {
        let audience = var("OAUTH_AUDIENCE").unwrap_or_else(|_| format!("{site}/mcp"));
        state = state.with_oauth(OAuth::from_seed_text(
            &secret_file("OAUTH_SIGNING_KEY_FILE")?,
            &site,
            &audience,
        )?);
    }

    // Two workers keep the footprint small on the shared server.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(8)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind(&bind)
            .await
            .map_err(|e| e.to_string())?;
        eprintln!("gateway listening on {bind}");
        serve(listener, router(Arc::new(state)))
            .await
            .map_err(|e| e.to_string())
    })
}

fn main() {
    if let Err(e) = run() {
        eprintln!("gateway: {e}");
        std::process::exit(1);
    }
}
