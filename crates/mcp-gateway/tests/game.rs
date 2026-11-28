//! Game tools over a real MCP client, against the match-server mock.

use mandate_mcp_gateway::MoeServer;
use mandate_types::PlayerId;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

async fn connect(player: Option<&str>) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    let mut server = MoeServer::new();
    if let Some(p) = player {
        server = server.with_dev_player(PlayerId::new(p));
    }
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(c).await.unwrap()
}

async fn call(
    c: &RunningService<RoleClient, ()>,
    name: &'static str,
    args: Value,
) -> CallToolResult {
    let p = CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    c.call_tool(p).await.unwrap()
}

fn body(r: &CallToolResult) -> Value {
    let t = serde_json::to_value(&r.content).unwrap()[0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    serde_json::from_str(&t).unwrap_or(Value::String(t))
}

fn charter() -> Value {
    json!({"brief": "Grow the Gulf coast and win by trade.", "pledges": ["keep_every_pact"], "risk": 2, "victory": "prosperity"})
}

#[tokio::test]
async fn every_spec_tool_is_listed_with_schemas() {
    let c = connect(Some("p1")).await;
    let tools = c.list_all_tools().await.unwrap();
    for name in [
        "list_countries",
        "create_civilization",
        "save_charter",
        "join_room",
        "get_moment",
        "submit_moment",
        "answer_offers",
        "get_replay",
        "get_rules",
        "report_feedback",
        "get_world",
    ] {
        assert!(tools.iter().any(|t| t.name == name), "missing {name}");
    }
    let submit = tools.iter().find(|t| t.name == "submit_moment").unwrap();
    let schema = serde_json::to_value(&submit.input_schema).unwrap();
    assert!(schema["required"]
        .as_array()
        .unwrap()
        .contains(&json!("match_id")));
    assert!(schema["properties"]["policy"].is_object());
}

#[tokio::test]
async fn a_moment_from_room_to_answer() {
    let c = connect(Some("p1")).await;
    let rooms = body(&call(&c, "list_countries", json!({})).await);
    assert_eq!(rooms["rooms"][0]["country"], "us");

    let civ = call(
        &c,
        "create_civilization",
        json!({"name": "Gulf League", "color": "#1F6FEB", "emblem": "wave"}),
    )
    .await;
    assert_eq!(body(&civ)["civilization"]["color"], "#1f6feb");
    let bad = call(
        &c,
        "create_civilization",
        json!({"name": "<script>", "color": "red", "emblem": "wave"}),
    )
    .await;
    assert_eq!(bad.is_error, Some(true));
    assert_eq!(
        call(&c, "save_charter", charter()).await.is_error,
        Some(false)
    );
    let risky = call(
        &c,
        "save_charter",
        json!({"brief": "x", "risk": 9, "victory": "prosperity"}),
    )
    .await;
    assert_eq!(risky.is_error, Some(true));

    let t = body(
        &call(
            &c,
            "join_room",
            json!({"country": "us", "civilization": "Gulf League", "charter": charter()}),
        )
        .await,
    );
    assert_eq!(t["ticket"]["seat"], "red");

    let m = body(
        &call(
            &c,
            "get_moment",
            json!({"match_id": "us-1", "rules_version": "old"}),
        )
        .await,
    );
    assert_eq!(m["season"], 10);
    assert_eq!(m["rules_changed"], true);

    let policy = json!({"weights": {"invest": 0.5, "link": 0.3, "care": 0.2}});
    let ok = call(
        &c,
        "submit_moment",
        json!({"match_id": "us-1", "policy": policy, "statement": "We build."}),
    )
    .await;
    assert_eq!(body(&ok)["accepted"], true);
    let junk = call(
        &c,
        "submit_moment",
        json!({"match_id": "us-1", "policy": {"weights": {"nukes": 1}}, "statement": ""}),
    )
    .await;
    assert!(body(&junk)
        .as_str()
        .unwrap()
        .contains("does not match the schema"));
}

#[tokio::test]
async fn player_tools_need_a_signed_in_player() {
    let c = connect(None).await;
    let r = call(&c, "get_moment", json!({"match_id": "us-1"})).await;
    assert_eq!(r.is_error, Some(true));
    assert!(body(&r).as_str().unwrap().contains("Sign in"));
    assert_eq!(
        call(&c, "list_countries", json!({})).await.is_error,
        Some(false)
    );
}
