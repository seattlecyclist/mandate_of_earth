//! The War Room entry point: `open_war_room` is marked for Claude's Artifacts
//! page and sidebar, and opens the world view with a useful start on `{}`.
//! https://claude.com/docs/connectors/building/mcp-apps/entry-points

use std::sync::Arc;

use mandate_mcp_gateway::apps::{versioned_uri, Views};
use mandate_mcp_gateway::war_room::{war_room, MAX_ROOMS, TOOL};
use mandate_mcp_gateway::MoeServer;
use mandate_types::services::WorldStore;
use mandate_types::{CivLook, Era, MatchId, MatchInfluence, PlayerId, RoomInfo, Share, World};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

async fn connect(server: MoeServer) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(c).await.unwrap()
}

fn text_json(r: &CallToolResult) -> Value {
    let t = serde_json::to_value(&r.content).unwrap()[0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    serde_json::from_str(&t).unwrap()
}

#[tokio::test]
async fn the_war_room_is_listed_as_a_global_entry_point_on_the_world_view() {
    let html = "<!doctype html><p>world</p>";
    let c =
        connect(MoeServer::new().with_views(Views::from_html([("world", html.to_owned())]))).await;
    let tools = c.list_all_tools().await.unwrap();
    let t = tools
        .iter()
        .find(|t| t.name == TOOL)
        .expect("open_war_room listed");
    let meta = serde_json::to_value(&t.meta).unwrap();
    assert_eq!(
        meta["openai/ui"],
        json!({"entrypoints": [{"type": "global"}]})
    );
    let uri = meta["ui"]["resourceUri"].as_str().unwrap();
    assert!(uri.starts_with("ui://"), "{uri}");
    assert_eq!(uri, versioned_uri("world", html));
    assert!(
        meta["ui"].get("visibility").is_none(),
        "the model can call it"
    );

    // What Claude requires of an entry point's tool.
    let title = t
        .annotations
        .as_ref()
        .and_then(|a| a.title.clone())
        .unwrap();
    assert!(title.len() <= 60 && !title.contains("Claude") && !title.contains("Anthropic"));
    assert_eq!(
        t.title.as_deref(),
        Some(title.as_str()),
        "Claude shows the top-level title"
    );
    assert!(
        !t.name.contains("__")
            && !t.name.contains("..")
            && !t.name.contains("._")
            && !t.name.contains("_.")
    );
    let schema = serde_json::to_value(&t.input_schema).unwrap();
    assert_eq!(schema["type"], "object");
    assert!(
        schema.get("required").is_none_or(|r| r == &json!([])),
        "every input optional: {schema}"
    );
    assert_eq!(t.annotations.as_ref().unwrap().read_only_hint, Some(true));

    // get_world still opens the same view, without the mark.
    let w = tools.iter().find(|t| t.name == "get_world").unwrap();
    let wm = serde_json::to_value(&w.meta).unwrap();
    assert_eq!(wm["ui"]["resourceUri"], uri);
    assert!(wm["openai/ui"].is_null());
}

#[tokio::test]
async fn no_world_view_no_entry_point() {
    let c = connect(MoeServer::new()).await;
    let tools = c.list_all_tools().await.unwrap();
    let t = tools.iter().find(|t| t.name == TOOL).unwrap();
    assert!(serde_json::to_value(&t.meta).unwrap()["openai/ui"].is_null());
}

#[tokio::test]
async fn empty_arguments_open_a_useful_start() {
    let world = Arc::new(mandate_types::mocks::MemoryWorld::default());
    let p1 = PlayerId::new("p1");
    world
        .save_civ(
            &p1,
            "Iron Prairie",
            &CivLook {
                color: "#c0392b".into(),
                emblem: "star".into(),
            },
        )
        .unwrap();
    let era = Era::at(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    );
    world
        .record_match(&MatchInfluence {
            match_id: MatchId::new("us-7"),
            country: "us".into(),
            era: era.id.clone(),
            influence: vec![Share {
                civ: "Iron Prairie".into(),
                share_permille: 700,
            }],
        })
        .unwrap();
    let c = connect(MoeServer::new().with_dev_player(p1).with_world(world)).await;
    let r = c
        .call_tool(CallToolRequestParams::new(TOOL).with_arguments(Default::default()))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");
    let v = r.structured_content.clone().unwrap();
    assert_eq!(
        text_json(&r),
        v,
        "text and structuredContent carry the same JSON"
    );
    // get_world's fields, so the world view draws them as they are.
    assert_eq!(v["era"]["id"], era.id.as_str());
    assert_eq!(v["you"], "Iron Prairie");
    assert_eq!(v["countries"][0]["holder"], "Iron Prairie");
    // The mock has no country maps, so no population weights the score.
    assert_eq!(
        v["standing"],
        json!({"civ": "Iron Prairie", "rank": 1, "score_permille": 0, "countries": 1})
    );
    assert_eq!(v["rooms"][0]["match_id"], "us-1");
    assert_eq!(v["war_room"], json!({"country": null, "signed_in": true}));
    assert!(v["next"].as_str().unwrap().contains("join_room"));

    // A host that sends no arguments at all gets the same start.
    let r = c.call_tool(CallToolRequestParams::new(TOOL)).await.unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");
    assert_eq!(r.structured_content.unwrap()["rooms"][0]["country"], "us");
}

#[tokio::test]
async fn signed_out_the_war_room_still_shows_the_world() {
    let c = connect(MoeServer::new()).await;
    let args = json!({"country": "US"}).as_object().unwrap().clone();
    let r = c
        .call_tool(CallToolRequestParams::new(TOOL).with_arguments(args))
        .await
        .unwrap();
    let v = r.structured_content.unwrap();
    assert!(v["you"].is_null() && v["standing"].is_null());
    assert!(v["countries"].is_array() && v["dominance"].is_array());
    assert_eq!(v["war_room"], json!({"country": "us", "signed_in": false}));
    assert!(v["next"].as_str().unwrap().contains("Sign in"));
}

#[test]
fn the_chosen_country_comes_first_then_the_soonest() {
    let room = |id: &str, country: &str, at: u64| RoomInfo {
        match_id: MatchId::new(id),
        country: country.into(),
        starts_at: at,
        seats: 4,
        players: 0,
    };
    let rooms = vec![
        room("us-2", "us", 300),
        room("br-1", "brazil", 100),
        room("us-1", "us", 200),
    ];
    let w = World::from_shares(Era::at(0), None, vec![], &Default::default());
    let ids = |v: &Value| -> Vec<String> {
        v["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["match_id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        ids(&war_room(&w, rooms.clone(), None, true)),
        ["br-1", "us-1", "us-2"]
    );
    assert_eq!(
        ids(&war_room(&w, rooms.clone(), Some(" us "), true)),
        ["us-1", "us-2", "br-1"]
    );
    let many: Vec<RoomInfo> = (0..20).map(|i| room(&format!("us-{i}"), "us", i)).collect();
    assert_eq!(
        war_room(&w, many, None, true)["rooms"]
            .as_array()
            .unwrap()
            .len(),
        MAX_ROOMS
    );
    // A civilization with no influence yet still has a standing.
    let w = World::from_shares(
        Era::at(0),
        Some("New Dawn".into()),
        vec![],
        &Default::default(),
    );
    assert_eq!(
        war_room(&w, vec![], None, true)["standing"],
        json!({"civ": "New Dawn", "rank": null, "score_permille": 0, "countries": 0})
    );
}
