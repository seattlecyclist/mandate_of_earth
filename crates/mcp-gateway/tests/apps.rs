//! MCP App views: served as ui:// resources and linked from their tools.

use mandate_mcp_gateway::apps::{Views, MIME};
use mandate_mcp_gateway::MoeServer;
use rmcp::model::ReadResourceRequestParams;
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};

async fn connect(views: Views) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(r) = MoeServer::new().with_views(views).serve(s).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(c).await.unwrap()
}

#[tokio::test]
async fn present_views_are_linked_and_served() {
    let views = Views::from_html([("match-live", "<!doctype html><p>live</p>".to_owned())]);
    let c = connect(views).await;
    let tools = c.list_all_tools().await.unwrap();
    let link = |name: &str| {
        let t = tools.iter().find(|t| t.name == name).unwrap();
        serde_json::to_value(&t.meta).unwrap()["ui"]["resourceUri"].clone()
    };
    assert_eq!(link("get_moment"), "ui://charter/match-live");
    assert_eq!(link("join_room"), "ui://charter/match-live");
    assert_eq!(link("submit_moment"), "ui://charter/match-live");
    assert_eq!(link("answer_offers"), "ui://charter/match-live");
    assert!(link("get_replay").is_null(), "no replay view, no link");
    let flat = |name: &str| {
        let t = tools.iter().find(|t| t.name == name).unwrap();
        serde_json::to_value(&t.meta).unwrap()["ui/resourceUri"].clone()
    };
    assert_eq!(
        flat("get_moment"),
        "ui://charter/match-live",
        "legacy flat key too"
    );
    assert!(flat("get_replay").is_null());

    let res = c.list_all_resources().await.unwrap();
    assert!(res.iter().any(|r| r.uri == "ui://charter/match-live"));
    assert!(!res.iter().any(|r| r.uri == "ui://charter/replay"));

    let r = c
        .read_resource(ReadResourceRequestParams::new("ui://charter/match-live"))
        .await
        .unwrap();
    let v = serde_json::to_value(&r.contents).unwrap();
    assert_eq!(v[0]["mimeType"], MIME);
    assert_eq!(
        v[0]["_meta"]["ui"]["csp"]["resourceDomains"],
        serde_json::json!([])
    );
    assert!(v[0]["text"].as_str().unwrap().contains("live"));
    assert!(c
        .read_resource(ReadResourceRequestParams::new("ui://charter/replay"))
        .await
        .is_err());
}

#[test]
fn views_load_from_a_directory() {
    let dir = std::env::temp_dir().join(format!("moe-views-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lobby.html"), "<p>lobby</p>").unwrap();
    std::fs::write(dir.join("unknown.html"), "<p>ignored</p>").unwrap();
    let v = Views::load(&dir).unwrap();
    assert_eq!(
        v.links(),
        vec![("list_countries", "ui://charter/lobby".to_owned())]
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        Views::load(&dir).is_err(),
        "a missing directory is an error, not zero views"
    );
}
