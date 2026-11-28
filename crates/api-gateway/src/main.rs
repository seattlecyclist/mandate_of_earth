//! Gateway server. Configured only from environment variables (see the table in README.md).

use mandate_api_gateway::mailer::ResendMailer;
use mandate_api_gateway::oauth::OAuth;
use mandate_api_gateway::persist::Persister;
use mandate_api_gateway::pg::PgBackend;
use mandate_api_gateway::{router, serve, AppState, Config};
use mandate_pii_vault::HttpVault;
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
    let site = var("GATEWAY_SITE_URL").unwrap_or_else(|_| "https://mandateofearth.com".into());
    let bind = var("GATEWAY_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into());

    let vault = HttpVault::from_env().map_err(|e| e.to_string())?;
    let mailer = ResendMailer::new(
        &secret_file("MAIL_API_KEY_FILE")?,
        &var("MAIL_FROM")?,
        &site,
    )?;
    let mut state = AppState::new(cfg, Arc::new(vault), Arc::new(mailer));
    // With a database, sessions and passkeys survive restarts; without one they live in memory only.
    if std::env::var("DATABASE_URL_FILE").is_ok() {
        let mut db = PgBackend::connect(&secret_file("DATABASE_URL_FILE")?)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let snapshot = db.load(now)?;
        state = state.with_persistence(Persister::spawn(db), snapshot);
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
