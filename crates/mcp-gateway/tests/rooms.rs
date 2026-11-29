//! Private rooms: create, share, join by code, start.

use std::sync::{Arc, Mutex};

use mandate_mcp_gateway::MoeServer;
use mandate_types::lobby::{PrivateRoom, RoomKind, RoomState, RoomView};
use mandate_types::services::MatchService;
use mandate_types::{
    Error, Event, JoinRequest, MatchId, MatchState, Moment, PlayerId, Result, SeatId, Ticket,
};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

#[derive(Default)]
struct Rooms {
    joins: Mutex<Vec<(String, String)>>,
    started: Mutex<bool>,
}

fn view() -> RoomView {
    RoomView {
        room: MatchId::new("us-p1"),
        country: "us".into(),
        kind: RoomKind::Private,
        state: RoomState::Waiting,
        starts_at: None,
        closes_at: Some(mandate_mcp_gateway::phone::unix_now() + 1800),
        match_id: None,
        host_name: Some("Portericans".into()),
        seats: vec![],
    }
}

impl MatchService for Rooms {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        Err(Error::NotFound(id.0.clone()))
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, _: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![])
    }
    fn create_private(&self, host: &PlayerId, req: &JoinRequest) -> Result<PrivateRoom> {
        if host.0 == "busy" {
            return Err(Error::Limit("one_open_room".into()));
        }
        assert_eq!(req.seat.as_ref().map(|s| s.0.as_str()), Some("blue"));
        let v = view();
        Ok(PrivateRoom {
            ticket: Ticket {
                match_id: v.room.clone(),
                seat: SeatId::new("blue"),
                starts_at: v.closes_at.unwrap(),
            },
            code: "K7WQ2MZP9R".into(),
            view: v,
        })
    }
    fn join_code(&self, p: &PlayerId, code: &str, _: &JoinRequest) -> Result<Ticket> {
        match code {
            "K7WQ2MZP9R" => {
                self.joins.lock().unwrap().push((p.0.clone(), code.into()));
                Ok(Ticket {
                    match_id: MatchId::new("us-p1"),
                    seat: SeatId::new("green"),
                    starts_at: mandate_mcp_gateway::phone::unix_now() + 1800,
                })
            }
            "CLOSED0000" => Err(Error::NotFound("closed".into())),
            _ => Err(Error::NotFound("unknown".into())),
        }
    }
    fn start_private(&self, host: &PlayerId) -> Result<()> {
        if host.0 != "host" {
            return Err(Error::Forbidden("not the host".into()));
        }
        *self.started.lock().unwrap() = true;
        Ok(())
    }
}

async fn connect(svc: Arc<Rooms>, player: &str) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(svc)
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

fn code(r: &CallToolResult) -> String {
    assert_eq!(r.is_error, Some(true), "{:?}", r.content);
    body(r)
        .as_str()
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .to_owned()
}

fn charter() -> Value {
    json!({"brief": "Grow the Gulf coast and win by trade.", "pledges": ["keep_every_pact"], "risk": 2, "victory": "prosperity"})
}

#[tokio::test]
async fn a_host_opens_a_room_friends_join_by_code_and_the_host_starts_it() {
    let svc = Arc::new(Rooms::default());
    let host = connect(svc.clone(), "host").await;
    let r = call(
        &host,
        "create_private_room",
        json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "seat": "blue"}),
    )
    .await;
    let v = body(&r);
    assert_eq!(v["code"], "K7WQ2MZP9R");
    assert_eq!(v["room_url"], "https://mandateofearth.com/r/K7WQ2MZP9R");
    let tell = v["tell_player_now"].as_str().unwrap();
    assert!(
        tell.contains("\n\nhttps://mandateofearth.com/r/K7WQ2MZP9R\n\n"),
        "the link sits on its own line: {tell}"
    );
    assert!(tell.contains("30 minutes"), "{tell}");
    assert!(v["invite_text"]
        .as_str()
        .unwrap()
        .contains("Join Mandate of Earth private room K7WQ2MZP9R"));
    assert!(v["invite_note"].as_str().unwrap().contains("share_invite"));
    assert!(
        r.structured_content.is_some(),
        "the lobby view gets the room"
    );

    // A friend joins with the code as typed from the link.
    let friend = connect(svc.clone(), "friend").await;
    let r = call(
        &friend,
        "join_room",
        json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "room_code": " k7wq-2mzp9r "}),
    )
    .await;
    let v = body(&r);
    assert_eq!(v["private"], true, "{v}");
    assert_eq!(v["ticket"]["seat"], "green");
    assert!(v["starts_when"]
        .as_str()
        .unwrap()
        .contains("host starts it"));
    assert!(
        v.get("starts_in_secs").is_none(),
        "no clock for a private room"
    );
    assert_eq!(svc.joins.lock().unwrap()[0].1, "K7WQ2MZP9R");

    assert_eq!(
        code(
            &call(
                &friend,
                "join_room",
                json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "room_code": "NOPE000000"})
            )
            .await
        ),
        "wrong_code"
    );
    assert_eq!(
        code(
            &call(
                &friend,
                "join_room",
                json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "room_code": "CLOSED0000"})
            )
            .await
        ),
        "closed"
    );
    assert_eq!(
        code(
            &call(
                &friend,
                "join_room",
                json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "room_code": "x!"})
            )
            .await
        ),
        "wrong_code"
    );
    assert_eq!(
        code(&call(&friend, "start_room", json!({})).await),
        "not_host"
    );

    let r = call(&host, "start_room", json!({})).await;
    assert_eq!(body(&r)["started"], true);
    assert!(*svc.started.lock().unwrap());

    let busy = connect(svc.clone(), "busy").await;
    assert_eq!(
        code(
            &call(
                &busy,
                "create_private_room",
                json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "seat": "blue"})
            )
            .await
        ),
        "one_open_room"
    );
}
