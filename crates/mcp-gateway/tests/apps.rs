//! MCP App views: served as ui:// resources and linked from their tools.

use mandate_mcp_gateway::apps::{versioned_uri, Views, MIME};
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
    let html = "<!doctype html><p>live</p>";
    let views = Views::from_html([("match-live", html.to_owned())]);
    let live = versioned_uri("match-live", html);
    assert!(live.starts_with("ui://charter/match-live?v=") && live.len() == 34);
    assert_ne!(
        live,
        versioned_uri("match-live", "<p>next build</p>"),
        "a new build is a new resource"
    );
    let c = connect(views).await;
    let tools = c.list_all_tools().await.unwrap();
    let link = |name: &str| {
        let t = tools.iter().find(|t| t.name == name).unwrap();
        serde_json::to_value(&t.meta).unwrap()["ui"]["resourceUri"].clone()
    };
    for t in ["get_moment", "join_room", "command", "spectate"] {
        assert_eq!(link(t), live.as_str(), "{t}");
    }
    // Answering a moment must not mount another board.
    assert!(link("submit_moment").is_null() && link("answer_offers").is_null());
    assert!(link("get_replay").is_null(), "no replay view, no link");
    let flat = |name: &str| {
        let t = tools.iter().find(|t| t.name == name).unwrap();
        serde_json::to_value(&t.meta).unwrap()["ui/resourceUri"].clone()
    };
    assert_eq!(flat("get_moment"), live.as_str(), "legacy flat key too");
    assert!(flat("get_replay").is_null());

    let res = c.list_all_resources().await.unwrap();
    assert!(res.iter().any(|r| r.uri == live));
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
    assert_eq!(v[0]["_meta"]["ui"]["preferredDisplayMode"], "fullscreen");
    // The versioned URI, and an older build's, serve the current build too.
    for u in [live.as_str(), "ui://charter/match-live?v=00000000"] {
        let r = c
            .read_resource(ReadResourceRequestParams::new(u))
            .await
            .unwrap();
        let v = serde_json::to_value(&r.contents).unwrap();
        assert!(v[0]["text"].as_str().unwrap().contains("live"), "{u}");
    }
    assert!(c
        .read_resource(ReadResourceRequestParams::new(
            "ui://charter/match-live?x=1"
        ))
        .await
        .is_err());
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
        vec![
            ("list_countries", versioned_uri("lobby", "<p>lobby</p>")),
            (
                "create_private_room",
                versioned_uri("lobby", "<p>lobby</p>")
            )
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        Views::load(&dir).is_err(),
        "a missing directory is an error, not zero views"
    );
}

#[tokio::test]
async fn new_clients_never_cache_a_view_build_and_hear_of_tool_changes() {
    let html = "<!doctype html><p>live</p>";
    let views = Views::from_html([("match-live", html.to_owned())]);
    let (s, c) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(r) = MoeServer::new().with_views(views).serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let lifecycle = rmcp::ClientLifecycleMode::Discover {
        preferred_versions: vec![rmcp::model::ProtocolVersion::V_2026_07_28],
    };
    let c = rmcp::serve_client_with_lifecycle((), c, lifecycle)
        .await
        .unwrap();
    let live = versioned_uri("match-live", html);
    let r = c
        .read_resource(ReadResourceRequestParams::new(live.as_str()))
        .await
        .unwrap();
    assert_eq!(r.ttl_ms, Some(0), "a view build is never kept");
    assert_eq!(r.cache_scope, Some(rmcp::model::CacheScope::Private));
    let list = c.list_resources(None).await.unwrap();
    assert_eq!(
        (list.ttl_ms, list.cache_scope),
        (Some(0), Some(rmcp::model::CacheScope::Private))
    );
    assert!(list.resources.iter().any(|r| r.uri == live));
    let tools = c.list_tools(None).await.unwrap();
    assert_eq!(
        (tools.ttl_ms, tools.cache_scope),
        (Some(0), Some(rmcp::model::CacheScope::Private)),
        "tool schemas change with builds too"
    );
    assert!(tools.tools.iter().any(|t| t.name == "join_room"));

    let mut f = rmcp::model::SubscriptionFilter::new();
    f.tools_list_changed = Some(true);
    let mut sub = c.listen(f).await.unwrap();
    assert_eq!(sub.acknowledged().tools_list_changed, Some(true));
    let n = tokio::time::timeout(std::time::Duration::from_secs(5), sub.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let v = serde_json::to_value(&n).unwrap();
    assert_eq!(v["method"], "notifications/tools/list_changed", "{v}");
}

#[test]
fn a_full_us_replay_map_fits_a_tool_result() {
    use mandate_mcp_gateway::replay::seasons_payload;
    use mandate_types::{SeasonOwners, SeatId, TerritoryId};
    let seats = ["red", "blue", "green", "gold"];
    let regions: Vec<String> = (0..142).map(|i| format!("us-xx-region{i:03}")).collect();
    let mut owners = std::collections::BTreeMap::new();
    for (i, r) in regions.iter().enumerate() {
        owners.insert(TerritoryId::new(r.as_str()), SeatId::new(seats[i % 4]));
    }
    let mut seasons = vec![];
    for s in 1..=40u32 {
        // A few regions change hands each season.
        for k in 0..4usize {
            let r = &regions[(s as usize * 7 + k * 31) % 142];
            owners.insert(
                TerritoryId::new(r.as_str()),
                SeatId::new(seats[(s as usize + k) % 4]),
            );
        }
        seasons.push(SeasonOwners {
            season: s,
            owners: owners.clone(),
        });
    }
    let full = serde_json::to_string(&seasons).unwrap().len();
    assert!(full > 100_000, "the full maps are the problem: {full}");
    let v = seasons_payload(&seasons);
    let size = serde_json::to_string(&v).unwrap().len();
    assert!(size < 25_000, "{size} characters");
    assert!(
        v.get("seasons").is_none(),
        "full maps are dropped once large"
    );
    let c = &v["season_changes"];
    assert_eq!(c["start"]["season"], 1);
    assert_eq!(c["changes"].as_array().unwrap().len(), 39);
    // Replaying the changes gives the last season's map.
    let mut map: std::collections::BTreeMap<String, String> = c["start"]["owners"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
        .collect();
    for ch in c["changes"].as_array().unwrap() {
        for (k, o) in ch["owners"].as_object().unwrap() {
            map.insert(k.clone(), o.as_str().unwrap().to_owned());
        }
    }
    let last: std::collections::BTreeMap<String, String> = seasons[39]
        .owners
        .iter()
        .map(|(k, v)| (k.0.clone(), v.0.clone()))
        .collect();
    assert_eq!(map, last);
    // A small map still carries the full seasons.
    assert!(seasons_payload(&seasons[..3]).get("seasons").is_some());
}
