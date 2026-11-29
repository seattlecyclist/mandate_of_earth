//! The views' app-only tools: spectate (the public feed) and view_log.

use std::sync::Arc;

use mandate_mcp_gateway::MoeServer;
use mandate_types::services::MatchService;
use mandate_types::{
    Command, Event, MatchId, MatchState, Moment, PlayerId, Result, Season, SeatId,
};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

/// One match with four events, one of them seat-only; `p1` holds red.
struct Feed;

impl MatchService for Feed {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        if id.0 == "gone" {
            return Err(mandate_types::Error::NotFound(id.0.clone()));
        }
        mandate_types::mocks::MockMatch.state(id)
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, id: &MatchId, cursor: u64) -> Result<Vec<Event>> {
        if id.0 == "gone" {
            return Err(mandate_types::Error::NotFound(id.0.clone()));
        }
        let all = [
            Event::SeasonStarted(id.clone(), Season(1)),
            Event::CommanderPicked(
                id.clone(),
                SeatId::new("red"),
                Command::Order("secret".into()),
            ),
            Event::Statement(id.clone(), SeatId::new("red"), "Houston builds.".into()),
            Event::SeasonStarted(id.clone(), Season(2)),
        ];
        Ok(all.into_iter().skip(cursor as usize).collect())
    }
    fn seat_of(&self, _: &MatchId, p: &PlayerId) -> Result<Option<SeatId>> {
        Ok((p.0 == "p1").then(|| SeatId::new("red")))
    }
    fn moment(&self, id: &MatchId, seat: &SeatId) -> Result<Option<mandate_types::MomentView>> {
        mandate_types::mocks::MockMatch.moment(id, seat)
    }
}

async fn connect(player: &str) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(Arc::new(Feed))
        .with_dev_player(PlayerId::new(player));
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

#[tokio::test]
async fn spectate_pages_the_public_feed_and_marks_the_board_open() {
    let c = connect("p1").await;
    let r = call(&c, "spectate", json!({"match_id": "us-1"})).await;
    let v = body(&r);
    assert_eq!(r.structured_content.as_ref(), Some(&v));
    assert_eq!(v["cursor"], 4, "the cursor counts seat-only events too");
    assert_eq!(v["events"].as_array().unwrap().len(), 3);
    assert!(!v.to_string().contains("secret"), "no Red Phone state");
    assert_eq!(v["state"]["id"], "us-1");
    let next = body(&call(&c, "spectate", json!({"match_id": "us-1", "cursor": 3})).await);
    assert_eq!(
        (
            next["cursor"].as_u64(),
            next["events"].as_array().unwrap().len()
        ),
        (Some(4), 1)
    );
    // A seated player polling the feed has the board open.
    let m = body(&call(&c, "get_moment", json!({"match_id": "us-1"})).await);
    assert_eq!(m["options_wanted"], true);
}

#[tokio::test]
async fn spectate_and_view_log_are_rate_limited_per_player() {
    let c = connect("eve").await;
    let mut last = None;
    for _ in 0..46 {
        last = Some(call(&c, "spectate", json!({"match_id": "us-1"})).await);
    }
    let last = last.unwrap();
    assert_eq!(last.is_error, Some(true));
    assert!(body(&last).as_str().unwrap().starts_with("limit:"));
    let ok = call(
        &c,
        "view_log",
        json!({"view": "match-live", "stage": "error", "message": "boom\nline two"}),
    )
    .await;
    assert_eq!(body(&ok)["ok"], true);
    for _ in 0..19 {
        call(&c, "view_log", json!({"view": "world", "stage": "booted"})).await;
    }
    let dropped = call(
        &c,
        "view_log",
        json!({"view": "world", "stage": "rendered"}),
    )
    .await;
    assert_eq!(body(&dropped)["dropped"], true);
    let bad = c
        .call_tool(
            CallToolRequestParams::new("view_log").with_arguments(
                json!({"view": "nope", "stage": "booted"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await;
    assert!(
        bad.is_err() || bad.unwrap().is_error == Some(true),
        "views are an enum"
    );
}

#[tokio::test]
async fn both_are_for_views_only() {
    let c = connect("p1").await;
    let tools = c.list_all_tools().await.unwrap();
    for name in ["spectate", "view_log", "get_board_data"] {
        let t = tools.iter().find(|t| t.name == name).expect(name);
        let meta = serde_json::to_value(&t.meta).unwrap();
        assert_eq!(meta["ui"]["visibility"], json!(["app"]), "{name}");
    }
}

#[test]
fn view_log_fields_are_clean() {
    let a: mandate_mcp_gateway::board::ViewLogArgs = serde_json::from_value(
        json!({"view": "match-live", "stage": "initialized", "message": format!("a\u{7}b{}", "x".repeat(300))}),
    )
    .unwrap();
    let (view, stage, msg) = a.fields();
    assert_eq!(
        (view.as_str(), stage.as_str()),
        ("match-live", "initialized")
    );
    assert!(msg.starts_with("ab") && msg.chars().count() == 200);
}

#[tokio::test]
async fn board_results_carry_a_newest_marker() {
    let c = connect("p1").await;
    let a = call(&c, "get_moment", json!({"match_id": "us-1"})).await;
    let b = call(&c, "get_moment", json!({"match_id": "us-1"})).await;
    let (sa, sb) = (
        a.structured_content.unwrap(),
        b.structured_content.clone().unwrap(),
    );
    assert!(sb["board"]["seq"].as_u64() > sa["board"]["seq"].as_u64());
    assert!(sb["board"]["createdAt"].as_u64().unwrap() > 1_700_000_000_000);
    let mut whole = sb.clone();
    whole.as_object_mut().unwrap().remove("board");
    assert_eq!(
        whole,
        body(&b),
        "structuredContent is the whole payload plus board"
    );
}

#[tokio::test]
async fn spectate_on_a_match_no_longer_on_the_server_is_final_not_an_error() {
    let c = connect("p1").await;
    let r = call(&c, "spectate", json!({"match_id": "gone", "cursor": 7})).await;
    assert_eq!(r.is_error, Some(false), "{:?}", r.content);
    let v = body(&r);
    assert_eq!(
        (v["status"].clone(), v["ended"].clone()),
        (json!("gone"), json!(true))
    );
    assert_eq!(v["cursor"], 7);
    assert!(v["note"].as_str().unwrap().contains("Stop polling"), "{v}");
}

#[tokio::test]
async fn get_board_data_serves_a_loaded_country_to_the_board_only() {
    let dir = std::env::temp_dir().join(format!("moe-board-data-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("board-data")).unwrap();
    let ca = json!({"country": "canada", "world_gz": "H4sI", "cities_gz": "H4sI", "regions": {"r": 1}, "nation": {"name": "Canada"}});
    std::fs::write(dir.join("board-data/canada.json"), ca.to_string()).unwrap();
    let views = mandate_mcp_gateway::apps::Views::load(&dir).unwrap();
    assert_eq!(views.board_countries(), ["canada"]);

    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(Arc::new(Feed))
        .with_views(views)
        .with_dev_player(PlayerId::new("p1"));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let c = ().serve(c).await.unwrap();
    let r = call(&c, "get_board_data", json!({"country": " Canada "})).await;
    assert_eq!(r.is_error, Some(false), "{:?}", r.content);
    assert_eq!(r.structured_content, Some(ca));
    assert!(
        serde_json::to_string(&r.content).unwrap().len() < 200,
        "the model never sees the payload"
    );
    let r = call(&c, "get_board_data", json!({"country": "atlantis"})).await;
    assert_eq!(r.is_error, Some(true));
    assert!(serde_json::to_string(&r.content)
        .unwrap()
        .contains("known: canada"));

    // A file whose country does not match its name stops startup.
    std::fs::write(
        dir.join("board-data/peru.json"),
        json!({"country": "chile"}).to_string(),
    )
    .unwrap();
    assert!(mandate_mcp_gateway::apps::Views::load(&dir).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
