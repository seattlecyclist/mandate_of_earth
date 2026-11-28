//! `mandate-mcp`: serve the Mandate of Earth MCP server.
//!
//! - `mandate-mcp` serves Streamable HTTP at `/mcp` on `MOE_MCP_ADDR`
//!   (default `127.0.0.1:8790`). `MOE_MCP_HOSTS` lists the Host headers to
//!   accept, comma separated (default `localhost,127.0.0.1`), which blocks
//!   DNS rebinding. The edge proxy terminates TLS in front of it.
//! - `mandate-mcp --stdio` serves one session on stdin and stdout, for local
//!   testing with an MCP inspector or Claude desktop's local config.

use std::sync::Arc;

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
    let service = StreamableHttpService::new(
        || Ok(MoeServer::new()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let app = axum::Router::new().nest_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("mandate-mcp listening on http://{addr}/mcp");
    axum::serve(listener, app).await?;
    Ok(())
}
