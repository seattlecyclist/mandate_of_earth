//! Who is calling. The OAuth layer in front of the MCP service verifies the
//! bearer token and inserts the caller's [`PlayerId`] into the HTTP request
//! extensions; tools read it here. Nothing else identifies a caller, and the
//! gateway never sees email or other personal data.

use mandate_types::PlayerId;
use rmcp::service::RequestContext;
use rmcp::RoleServer;

/// The authenticated player for this request, or the local dev player when
/// the server runs without auth (stdio and tests only).
pub fn player_of(ctx: &RequestContext<RoleServer>, dev: Option<&PlayerId>) -> Option<PlayerId> {
    ctx.extensions
        .get::<http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<PlayerId>().cloned())
        .or_else(|| dev.cloned())
}
