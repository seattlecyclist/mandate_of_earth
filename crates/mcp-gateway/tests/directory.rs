//! What Anthropic's connector directory checks on every tool: a title, the
//! applicable readOnlyHint or destructiveHint, and a name of 64 characters or fewer.
//! https://claude.com/docs/connectors/building/review-criteria

use mandate_mcp_gateway::MoeServer;
use rmcp::ServiceExt;

#[tokio::test]
async fn every_tool_meets_the_directory_rules() {
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let running = MoeServer::new()
            .serve(server_io)
            .await
            .expect("server starts");
        let _ = running.waiting().await;
    });
    let client = ().serve(client_io).await.expect("client connects");
    let tools = client.list_all_tools().await.unwrap();
    assert!(
        tools.len() >= 12,
        "expected every tool, got {}",
        tools.len()
    );
    for t in &tools {
        let a = t
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("{}: no annotations", t.name));
        assert!(
            a.title.as_deref().is_some_and(|s| !s.is_empty()),
            "{}: no title",
            t.name
        );
        assert!(
            a.read_only_hint == Some(true) || a.destructive_hint.is_some(),
            "{}: needs readOnlyHint true or a destructiveHint",
            t.name
        );
        assert!(t.name.len() <= 64, "{}: name over 64 characters", t.name);
        let d = t.description.as_deref().unwrap_or_default();
        assert!(d.len() >= 40, "{}: description too thin for review", t.name);
    }
}
