//! The MCP handler: tools, resources and prompts.

use rmcp::handler::server::router::prompt::PromptRouter;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{
    CallToolResult, ContentBlock, GetPromptResult, Implementation, ListResourcesResult,
    PaginatedRequestParams, PromptMessage, ReadResourceRequestParams, ReadResourceResponse,
    ReadResourceResult, Resource, ResourceContents, Role, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{prompt, prompt_handler, prompt_router, tool, tool_handler, tool_router};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};

use crate::onboarding::{rules_document, INSTRUCTIONS, RULES_URI, RULES_VERSION};

/// The Mandate of Earth MCP server.
#[derive(Clone)]
pub struct MoeServer {
    tool_router: ToolRouter<Self>,
    prompt_router: PromptRouter<Self>,
}

impl Default for MoeServer {
    fn default() -> Self {
        Self::new()
    }
}

impl MoeServer {
    /// A server with every tool and prompt registered.
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
            prompt_router: Self::prompt_router(),
        }
    }
}

#[allow(missing_docs)] // the macros generate undocumented helpers
#[tool_router]
impl MoeServer {
    /// Full rules, victory paths and three worked examples, versioned.
    #[tool(
        description = "The full rules of Mandate of Earth, the five victory paths and three worked examples (a charter, a complete moment, a pact and a betrayal). The first line gives the rules version; get_moment says when it changes. Read this before your first match.",
        annotations(
            title = "Get the rules",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_rules(&self) -> CallToolResult {
        CallToolResult::success(vec![ContentBlock::text(rules_document())])
    }
}

#[allow(missing_docs)]
#[prompt_router]
impl MoeServer {
    /// Teach the model the game before it plays.
    #[prompt(
        name = "how_to_play",
        description = "Learn to play Mandate of Earth: the rules, the victory paths and worked examples, then start a match."
    )]
    async fn how_to_play(&self) -> GetPromptResult {
        GetPromptResult::new(vec![
            PromptMessage::new_text(
                Role::User,
                format!(
                    "I want to play Mandate of Earth. Here are the rules. Read them, then help me create a civilization, write a charter and join a room.\n\n{}",
                    rules_document()
                ),
            ),
        ])
        .with_description("How to play Mandate of Earth")
    }
}

fn rules_resource() -> Resource {
    Resource::new(RULES_URI, "rules")
        .with_title("Mandate of Earth rules")
        .with_description(format!(
            "Full rules and worked examples, version {RULES_VERSION}"
        ))
        .with_mime_type("text/markdown")
}

#[tool_handler(router = self.tool_router)]
#[prompt_handler(router = self.prompt_router)]
impl ServerHandler for MoeServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_prompts()
                .enable_resources()
                .build(),
        )
        .with_server_info(
            Implementation::new("mandate-of-earth", env!("CARGO_PKG_VERSION"))
                .with_title("Mandate of Earth")
                .with_website_url("https://mandateofearth.com"),
        )
        .with_instructions(INSTRUCTIONS)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(ListResourcesResult::with_all_items(vec![rules_resource()]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        if request.uri != RULES_URI {
            return Err(McpError::resource_not_found("unknown resource", None));
        }
        Ok(ReadResourceResult::new(vec![
            ResourceContents::text(rules_document(), RULES_URI).with_mime_type("text/markdown")
        ])
        .into())
    }
}
