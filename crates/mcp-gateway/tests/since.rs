//! get_moment after the first moment: last_window_summary and changed_regions.

use std::sync::{Arc, Mutex};

use mandate_mcp_gateway::MoeServer;
use mandate_types::services::MatchService;
use mandate_types::{
    Event, MatchId, MatchState, Moment, MomentKind, MomentView, PlayerId, Result, Season, SeatId,
};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

/// Season 1: red holds a and b, blue c and d. Season 10: red took c, blue took b.
struct Game(Mutex<u32>);

impl MatchService for Game {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        mandate_types::mocks::MockMatch.state(id)
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, _: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![])
    }
    fn seat_of(&self, _: &MatchId, _: &PlayerId) -> Result<Option<SeatId>> {
        Ok(Some(SeatId::new("red")))
    }
    fn moment(&self, id: &MatchId, seat: &SeatId) -> Result<Option<MomentView>> {
        let season = *self.0.lock().unwrap();
        let (regions, war, treasury, rank) = match season {
            0 => (
                json!({"a": "red", "b": "red", "c": "blue", "d": "blue"}),
                json!([]),
                100,
                2,
            ),
            _ => (
                json!({"a": "red", "b": "blue", "c": "red", "d": "red"}),
                json!(["blue"]),
                250,
                1,
            ),
        };
        let situation = json!({
            "context": {"regions": regions, "at_war_with": war},
            "digest": {"season": season + 1, "treasury": treasury,
                "standings": [{"seat": "red", "rank": rank}],
                "events": ["blue declared war on red", "red took c from blue"]},
        });
        let m = Moment {
            match_id: id.clone(),
            seat: seat.clone(),
            season: Season(season),
            kind: MomentKind::Propose,
            deadline_secs: 30,
        };
        Ok(Some(MomentView::new(m, situation.to_string())))
    }
}

async fn connect(g: Arc<Game>) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(256 * 1024);
    let server = MoeServer::new()
        .with_matches(g)
        .with_dev_player(PlayerId::new("p1"));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(c).await.unwrap()
}

async fn moment(c: &RunningService<RoleClient, ()>, extra: Value) -> Value {
    let mut args = json!({"match_id": "us-1"});
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let p =
        CallToolRequestParams::new("get_moment").with_arguments(args.as_object().unwrap().clone());
    let r: CallToolResult = c.call_tool(p).await.unwrap();
    let t = serde_json::to_value(&r.content).unwrap()[0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    serde_json::from_str(&t).unwrap()
}

#[tokio::test]
async fn the_second_moment_sends_what_changed_and_why() {
    let g = Arc::new(Game(Mutex::new(0)));
    let c = connect(g.clone()).await;
    let first = moment(&c, json!({})).await;
    assert_eq!(
        first["situation"]["context"]["regions"]["a"], "red",
        "the first moment has the full map"
    );
    assert!(first.get("last_window_summary").is_none());

    *g.0.lock().unwrap() = 9;
    let v = moment(&c, json!({})).await;
    let ctx = &v["situation"]["context"];
    assert!(ctx.get("regions").is_none(), "{v}");
    assert_eq!(
        ctx["changed_regions"],
        json!({"b": "blue", "c": "red", "d": "red"})
    );
    assert!(v["map_note"].as_str().unwrap().contains("full_map"));

    let s = &v["last_window_summary"];
    assert_eq!(s["since_season"], 1);
    assert_eq!(
        s["regions_gained"],
        json!([{"region": "c", "from": "blue"}, {"region": "d", "from": "blue"}])
    );
    assert_eq!(s["regions_lost"], json!([{"region": "b", "to": "blue"}]));
    assert_eq!(s["land_change_by_seat"], json!({"blue": -1, "red": 1}));
    assert_eq!(s["wars_started"], json!(["blue"]));
    assert_eq!(s["treasury_change"], 150);
    assert_eq!(s["causes"][0], "blue declared war on red");
    assert_eq!(
        s["text"],
        "Since season 1: you gained 2 and lost 1 regions, rank 2 to 1, treasury +150, now at war with blue."
    );

    // Asking again about the same moment gives the same answer; full_map gives every region.
    assert_eq!(moment(&c, json!({})).await["last_window_summary"], *s);
    let full = moment(&c, json!({"full_map": true})).await;
    assert_eq!(full["situation"]["context"]["regions"]["d"], "red");
    let board = moment(&c, json!({"from_board": true})).await;
    assert!(
        board["situation"]["context"]["regions"].is_object(),
        "the board keeps the full map"
    );
}
