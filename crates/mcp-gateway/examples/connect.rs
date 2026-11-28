//! Connect an MCP client in-process and print what a new agent learns.
//! `cargo run -p mandate-mcp-gateway --example connect`

use mandate_mcp_gateway::MoeServer;
use rmcp::model::{CallToolRequestParams, GetPromptRequestParams, ReadResourceRequestParams};
use rmcp::ServiceExt;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(s) = MoeServer::new().serve(server_io).await {
            let _ = s.waiting().await;
        }
    });
    let client = ().serve(client_io).await?;
    let info = client.peer_info().ok_or("no server info")?;
    let ins = info.instructions.clone().unwrap_or_default();
    println!(
        "== initialize: instructions ({} words)",
        ins.split_whitespace().count()
    );
    println!("{ins}");
    let tools = client.list_all_tools().await?;
    println!(
        "== tools: {:?}",
        tools.iter().map(|t| t.name.to_string()).collect::<Vec<_>>()
    );
    let resources = client.list_all_resources().await?;
    println!(
        "== resources: {:?}",
        resources.iter().map(|r| r.uri.clone()).collect::<Vec<_>>()
    );
    let rules = client
        .call_tool(CallToolRequestParams::new("get_rules"))
        .await?;
    let text = serde_json::to_value(&rules.content)?[0]["text"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    println!("== get_rules: {} lines; headings:", text.lines().count());
    text.lines()
        .filter(|l| l.starts_with('#'))
        .for_each(|l| println!("  {l}"));
    let res = client
        .read_resource(ReadResourceRequestParams::new("rules://current"))
        .await?;
    println!(
        "== rules://current: same text = {}",
        serde_json::to_value(&res.contents)?[0]["text"] == text.as_str()
    );
    let p = client
        .get_prompt(GetPromptRequestParams::new("how_to_play"))
        .await?;
    println!(
        "== prompt how_to_play: {} message(s), {:?}",
        p.messages.len(),
        p.description
    );
    client.cancel().await?;
    Ok(())
}
