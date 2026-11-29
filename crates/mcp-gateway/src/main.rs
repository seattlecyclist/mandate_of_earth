//! `mandate-mcp`: serve the Mandate of Earth MCP server.
//!
//! - `mandate-mcp` serves Streamable HTTP at `/mcp` on `MOE_MCP_ADDR`
//!   (default `127.0.0.1:8790`). `MOE_MCP_HOSTS` lists the Host headers to
//!   accept, comma separated (default `localhost,127.0.0.1`), which blocks
//!   DNS rebinding. The edge proxy terminates TLS in front of it.
//!   Every request needs an access token from the authorization server:
//!   `MOE_OAUTH_JWKS` names its JWKS file, `MOE_OAUTH_ISSUER` (default
//!   `https://mandateofearth.com`) and `MOE_MCP_RESOURCE` (default
//!   `https://mandateofearth.com/mcp`) are the required `iss` and `aud`.
//!   `MOE_MCP_STATE_KEY_FILE` holds the 32+ byte key that seals consent state,
//!   the same on every instance. Without `MOE_OAUTH_JWKS` the server refuses
//!   to start unless `MOE_MCP_DEV=1`, which also binds only to loopback.
//!   `MOE_MCP_VIEWS` names the directory holding the built MCP App views
//!   (`lobby.html`, `match-live.html`, ...); tools link only to views found.
//! - `mandate-mcp --stdio` serves one session on stdin and stdout, for local
//!   testing with an MCP inspector or Claude desktop's local config.

use std::sync::Arc;

use mandate_mcp_gateway::auth::{require_token, AuthConfig};
use mandate_mcp_gateway::MoeServer;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::ServiceExt;

/// Largest accepted request body. Every tool input is small and schema-capped.
const MAX_BODY: usize = 64 * 1024;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|a| a == "--stdio") {
        let running = MoeServer::new().serve(rmcp::transport::stdio()).await?;
        running.waiting().await?;
        return Ok(());
    }
    let addr = std::env::var("MOE_MCP_ADDR").unwrap_or_else(|_| "127.0.0.1:8790".into());
    let hosts: Vec<String> = std::env::var("MOE_MCP_HOSTS")
        .unwrap_or_else(|_| "localhost,127.0.0.1".into())
        .split(',')
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .collect();
    let config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(hosts)
        .with_max_request_body_bytes(MAX_BODY);
    let mut server = MoeServer::new();
    if let Ok(dir) = std::env::var("MOE_MCP_VIEWS") {
        server = server.with_views(mandate_mcp_gateway::apps::Views::load(dir.as_ref())?);
    }
    if let Ok(path) = std::env::var("MOE_MCP_STATE_KEY_FILE") {
        server = server.with_state_key(std::fs::read(path)?.trim_ascii())?;
    }
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let dev = std::env::var("MOE_MCP_DEV").is_ok_and(|v| v == "1");
    let app = match std::env::var("MOE_OAUTH_JWKS") {
        Ok(path) => {
            let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.into());
            let auth = Arc::new(AuthConfig {
                resource: env("MOE_MCP_RESOURCE", "https://mandateofearth.com/mcp"),
                issuer: env("MOE_OAUTH_ISSUER", "https://mandateofearth.com"),
                keys: AuthConfig::keys_from_jwks(&std::fs::read_to_string(path)?)?,
            });
            let meta = auth.metadata();
            axum::Router::new()
                .nest_service("/mcp", service)
                .layer(axum::middleware::from_fn_with_state(auth, require_token))
                .route(
                    "/.well-known/oauth-protected-resource",
                    axum::routing::get(move || async move { axum::Json(meta) }),
                )
        }
        Err(_) if dev && addr.starts_with("127.0.0.1:") => {
            axum::Router::new().nest_service("/mcp", service)
        }
        Err(_) => return Err("MOE_OAUTH_JWKS is required (or MOE_MCP_DEV=1 on 127.0.0.1)".into()),
    };
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("mandate-mcp listening on http://{addr}/mcp");
    axum::serve(listener, app).await?;
    Ok(())
}
