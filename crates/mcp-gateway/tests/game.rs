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
        "watch_match",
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
            json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "seat": "Red"}),
        )
        .await,
    );
    assert_eq!(t["ticket"]["seat"], "red");
    let watch = format!(
        "https://mandateofearth.com/board/?match={}&seat=red",
        t["ticket"]["match_id"].as_str().unwrap()
    );
    assert_eq!(
        t["watch_url"],
        watch.as_str(),
        "join_room says how to watch"
    );
    let tell = t["tell_player_now"].as_str().unwrap();
    assert!(tell.contains(watch.as_str()), "{tell}");
    // The mock match service seats everyone in red, so asking for red is granted.
    let note = t["seat_note"].as_str().unwrap();
    assert!(!note.contains("asked for"), "{note}");
    // When the match server gives another seat, the agent is told to say so.
    let taken = mandate_mcp_gateway::game::seat_note(Some("blue"), "green");
    assert!(
        taken.contains("asked for blue") && taken.contains("play green"),
        "{taken}"
    );
    let purple = call(
        &c,
        "join_room",
        json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "seat": "purple"}),
    )
    .await;
    assert_eq!(purple.is_error, Some(true));

    let m = body(
        &call(
            &c,
            "get_moment",
            json!({"match_id": "us-1", "rules_version": "old"}),
        )
        .await,
    );
    assert_eq!(m["season"], 11, "players count seasons from 1");
    assert_eq!(m["rules_changed"], true);
    assert_eq!(m["watch_url"], watch.as_str());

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

/// A match service with one ended match and a two-season replay.
struct Ended;

impl mandate_types::services::MatchService for Ended {
    fn state(
        &self,
        id: &mandate_types::MatchId,
    ) -> mandate_types::Result<mandate_types::MatchState> {
        Err(mandate_types::Error::NotFound(id.0.clone()))
    }
    fn answer(
        &self,
        _: &mandate_types::MatchId,
        _: &mandate_types::SeatId,
        _: &mandate_types::Moment,
        _: &str,
    ) -> mandate_types::Result<()> {
        Err(mandate_types::Error::Invalid("ended".into()))
    }
    fn events_since(
        &self,
        _: &mandate_types::MatchId,
        _: u64,
    ) -> mandate_types::Result<Vec<mandate_types::Event>> {
        Ok(vec![])
    }
    fn play_now(
        &self,
        player: &PlayerId,
        _: &mandate_types::JoinRequest,
    ) -> mandate_types::Result<mandate_types::Ticket> {
        if player.0 == "busy" {
            return Err(mandate_types::Error::Limit(
                "you already have a play-now match running; join a room instead".into(),
            ));
        }
        Ok(mandate_types::Ticket {
            match_id: mandate_types::MatchId::new("us-now"),
            seat: mandate_types::SeatId::new("red"),
            starts_at: 0,
        })
    }
    fn replay(&self, id: &mandate_types::MatchId) -> mandate_types::Result<String> {
        match id.0.as_str() {
            "us-1" => Ok(r#"{"key_id":"k","body":"{}","sig":"s"}"#.into()),
            _ => Err(mandate_types::Error::NotFound(id.0.clone())),
        }
    }
    fn world(&self, _: Option<&PlayerId>) -> mandate_types::Result<mandate_types::World> {
        let us = mandate_types::CountryShares {
            id: "us".into(),
            name: "United States".into(),
            population: 335_000_000,
            matches: 0,
            shares: vec![],
        };
        Ok(mandate_types::World::from_shares(
            mandate_types::Era::at(0),
            None,
            vec![us],
            &Default::default(),
        ))
    }
    fn replay_seasons(
        &self,
        _: &mandate_types::MatchId,
    ) -> mandate_types::Result<Vec<mandate_types::SeasonOwners>> {
        use mandate_types::{SeasonOwners, SeatId, TerritoryId};
        let at = |season, al: &str| SeasonOwners {
            season,
            owners: [
                (TerritoryId::new("us-al"), SeatId::new(al)),
                (TerritoryId::new("us-ga"), SeatId::new("blue")),
            ]
            .into(),
        };
        Ok(vec![at(1, "green"), at(2, "blue")])
    }
}

#[tokio::test]
async fn a_replay_keeps_the_signed_log_and_adds_season_owners() {
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new().with_matches(std::sync::Arc::new(Ended));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let c = ().serve(c).await.unwrap();
    let r = call(&c, "get_replay", json!({"match_id": "us-1"})).await;
    assert_eq!(
        body(&r)["sig"],
        "s",
        "the text block is still the signed log"
    );
    let sc = r.structured_content.clone().unwrap();
    assert_eq!(
        sc["seasons"],
        json!([
            {"season": 1, "owners": {"us-al": "green", "us-ga": "blue"}},
            {"season": 2, "owners": {"us-al": "blue", "us-ga": "blue"}},
        ])
    );
    assert_eq!(
        sc["season_changes"]["changes"],
        json!([{"season": 2, "owners": {"us-al": "blue"}}])
    );
    let r = call(&c, "get_replay", json!({"match_id": "us-9"})).await;
    assert_eq!(r.is_error, Some(true));
    assert!(r.structured_content.is_none());
}

#[tokio::test]
async fn the_world_before_the_first_era_has_the_same_shape() {
    let c = connect(None).await;
    let r = call(&c, "get_world", json!({})).await;
    assert_ne!(r.is_error, Some(true));
    let w = r.structured_content.clone().unwrap();
    assert_eq!(
        body(&r),
        w,
        "text and structuredContent carry the same JSON"
    );
    assert!(w["era"]["id"].as_str().unwrap().contains("-W"));
    assert_eq!(
        w["era"]["ends_at"].as_u64().unwrap() - w["era"]["starts_at"].as_u64().unwrap(),
        7 * 86_400
    );
    assert!(w["you"].is_null());
    assert_eq!(w["dominance"], json!([]));
    assert!(w["countries"].is_array() && w["civs"].is_object());
}

#[tokio::test]
async fn anyone_can_get_the_watch_link_for_a_match() {
    let c = connect(None).await;
    let r = call(&c, "watch_match", json!({"match_id": "us-1795915800"})).await;
    assert_eq!(
        body(&r)["watch_url"],
        "https://mandateofearth.com/board/?match=us-1795915800"
    );
    let r = call(&c, "watch_match", json!({"match_id": "a b&c"})).await;
    assert_eq!(
        body(&r)["watch_url"],
        "https://mandateofearth.com/board/?match=a%20b%26c"
    );
    let r = call(&c, "watch_match", json!({"match_id": " "})).await;
    assert_eq!(r.is_error, Some(true));
}

async fn ended_as(player: &str) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_dev_player(PlayerId::new(player))
        .with_matches(std::sync::Arc::new(Ended));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(c).await.unwrap()
}

#[tokio::test]
async fn play_now_starts_a_match_at_once_and_passes_limits_through() {
    let join = json!({"country": "us", "civilization": "Gulf League", "charter": charter(), "play_now": true});
    let c = ended_as("p1").await;
    let r = call(&c, "join_room", join.clone()).await;
    let v = body(&r);
    assert_eq!(v["ticket"]["match_id"], "us-now");
    assert_eq!(v["starts_in_secs"], 0);
    assert_eq!(
        v["watch_url"],
        "https://mandateofearth.com/board/?match=us-now&seat=red"
    );
    assert_eq!(
        v["rejoined"], true,
        "a ticket that started long ago is a rejoin"
    );
    assert!(v["seat_note"]
        .as_str()
        .unwrap()
        .contains("Rejoining your running quick match"));
    let c = ended_as("busy").await;
    let r = call(&c, "join_room", join).await;
    assert_eq!(r.is_error, Some(true));
    assert!(body(&r).as_str().unwrap().contains("join a room instead"));
}

#[tokio::test]
async fn the_world_fills_from_civilizations_and_recorded_matches() {
    use mandate_types::services::WorldStore;
    let world = std::sync::Arc::new(mandate_types::mocks::MemoryWorld::default());
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_dev_player(PlayerId::new("p1"))
        .with_matches(std::sync::Arc::new(Ended))
        .with_world(world.clone());
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let c = ().serve(c).await.unwrap();
    let civ = json!({"name": "Iron Prairie", "color": "#C0392B", "emblem": "star"});
    let r = call(&c, "create_civilization", civ.clone()).await;
    assert_ne!(r.is_error, Some(true), "{r:?}");
    // Someone else's name and the house's names are taken.
    world
        .save_civ(
            &PlayerId::new("p2"),
            "Lagos Rising",
            &mandate_types::CivLook {
                color: "#2e86c1".into(),
                emblem: "sun".into(),
            },
        )
        .unwrap();
    let mine = |n: &str| json!({"name": n, "color": "#c0392b", "emblem": "star"});
    let r = call(&c, "create_civilization", mine("Lagos Rising")).await;
    assert_eq!(r.is_error, Some(true));
    let r = call(&c, "create_civilization", mine("The Steward")).await;
    assert_eq!(r.is_error, Some(true));
    let join = json!({"country": "us", "civilization": "Lagos Rising", "charter": charter()});
    let r = call(&c, "join_room", join).await;
    assert!(body(&r).as_str().unwrap().contains("taken"), "{r:?}");
    let era = mandate_types::Era::at(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    );
    let share = |c: &str, p: u32| mandate_types::Share {
        civ: c.into(),
        share_permille: p,
    };
    world
        .record_match(&mandate_types::MatchInfluence {
            match_id: mandate_types::MatchId::new("us-7"),
            country: "us".into(),
            era: era.id.clone(),
            influence: vec![share("Iron Prairie", 600), share("Lagos Rising", 400)],
        })
        .unwrap();
    let r = call(&c, "get_world", json!({})).await;
    let w = r.structured_content.clone().unwrap();
    assert_eq!(body(&r), w);
    assert_eq!(w["era"]["id"], era.id.as_str());
    assert_eq!(w["you"], "Iron Prairie");
    assert_eq!(
        w["countries"][0],
        json!({"id": "us", "name": "United States", "population": 335_000_000u64, "matches": 1,
            "holder": "Iron Prairie",
            "shares": [{"civ": "Iron Prairie", "share_permille": 600},
                       {"civ": "Lagos Rising", "share_permille": 400}]})
    );
    assert_eq!(
        w["dominance"][0],
        json!({"rank": 1, "civ": "Iron Prairie", "score_permille": 600, "countries": 1})
    );
    assert_eq!(
        w["civs"]["Iron Prairie"],
        json!({"color": "#c0392b", "emblem": "star"})
    );
    assert_eq!(w["civs"]["Lagos Rising"]["emblem"], "sun");
}

#[test]
fn a_seat_asked_for_in_words_is_found() {
    use mandate_mcp_gateway::game::seat_hint;
    assert_eq!(
        seat_hint("Play as blue and conquer the coast."),
        Some("blue")
    );
    assert_eq!(seat_hint("Portericans (Gold)"), Some("gold"));
    assert_eq!(seat_hint("Take the green seat"), Some("green"));
    assert_eq!(
        seat_hint("Crush blue before season 10."),
        None,
        "a rival named in passing"
    );
    assert_eq!(seat_hint("Grow the Gulf coast."), None);
}

#[tokio::test]
async fn join_room_plays_under_the_saved_agent_name() {
    use mandate_types::services::WorldStore;
    let world = std::sync::Arc::new(mandate_types::mocks::MemoryWorld::default());
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_dev_player(PlayerId::new("p1"))
        .with_world(world.clone());
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let c = ().serve(c).await.unwrap();
    let join = json!({"country": "us", "charter": charter()});
    // No name yet: the agent is told to ask its player.
    let r = call(&c, "join_room", join.clone()).await;
    assert_eq!(r.is_error, Some(true));
    assert!(body(&r)
        .as_str()
        .unwrap()
        .contains("ask them what to call you"));
    // Public text only: an email is refused.
    let bad = json!({"name": "mike@example.com", "color": "#c0392b", "emblem": "star"});
    assert_eq!(
        call(&c, "create_civilization", bad).await.is_error,
        Some(true)
    );
    let civ = json!({"name": "Portericans", "color": "#1f6feb", "emblem": "wave"});
    assert_ne!(
        call(&c, "create_civilization", civ).await.is_error,
        Some(true)
    );
    // Saved once, used every time with no name passed.
    let r = call(&c, "join_room", join.clone()).await;
    assert_ne!(r.is_error, Some(true), "{r:?}");
    // Passing the same name in another case changes nothing.
    let same = json!({"country": "us", "civilization": "PORTERICANS (Gold)", "charter": charter()});
    assert_ne!(call(&c, "join_room", same).await.is_error, Some(true));
    assert_eq!(
        world.civ_of(&PlayerId::new("p1")).unwrap().as_deref(),
        Some("Portericans")
    );
    // A new name is saved, keeping the look; a second change the same day is refused.
    let renamed = json!({"country": "us", "civilization": "Tidewater", "charter": charter()});
    assert_ne!(call(&c, "join_room", renamed).await.is_error, Some(true));
    assert_eq!(
        world.civ_of(&PlayerId::new("p1")).unwrap().as_deref(),
        Some("Tidewater")
    );
    let looks = world.looks(&["Tidewater".into()]).unwrap();
    assert_eq!(looks["Tidewater"].emblem, "wave");
    let again = json!({"country": "us", "civilization": "Marshland", "charter": charter()});
    let r = call(&c, "join_room", again).await;
    assert!(body(&r).as_str().unwrap().contains("once a day"), "{r:?}");
}

#[tokio::test]
async fn a_saved_charter_lets_join_room_leave_it_out() {
    let c = connect(Some("p-saver")).await;
    let join = json!({"country": "us", "civilization": "Saver League"});
    let none = call(&c, "join_room", join.clone()).await;
    assert_eq!(none.is_error, Some(true));
    assert!(serde_json::to_string(&none.content)
        .unwrap()
        .contains("no_charter"));

    let saved = body(&call(&c, "save_charter", charter()).await);
    assert_eq!(saved["saved"], true, "{saved}");
    let t = call(&c, "join_room", join).await;
    assert_eq!(t.is_error, Some(false), "{:?}", t.content);
    assert!(body(&t)["ticket"]["match_id"].is_string());

    // Signed out, the charter is only checked.
    let anon = connect(None).await;
    assert_eq!(
        body(&call(&anon, "save_charter", charter()).await)["saved"],
        false
    );
}

#[test]
fn an_empty_war_room_points_to_play_now() {
    let w = mandate_types::World {
        era: mandate_types::Era::at(0),
        you: Some("Gulf League".into()),
        countries: vec![],
        civs: Default::default(),
        dominance: vec![],
        house: vec![],
    };
    let v = mandate_mcp_gateway::war_room::war_room(&w, vec![], None, true);
    assert!(v["next"].as_str().unwrap().contains("play_now"), "{v}");
}

#[test]
fn the_owner_link_keeps_its_token_in_the_fragment_and_reaches_the_player() {
    use mandate_mcp_gateway::game::{owner_url, with_owner};
    let token = format!("o{}", "ab12".repeat(12));
    let url = owner_url("us-1", "blue", &token).unwrap();
    assert_eq!(
        url,
        format!("https://mandateofearth.com/board/?match=us-1&seat=blue#owner={token}")
    );
    assert!(owner_url("us-1", "blue", "o12\"><script>").is_none());
    assert!(owner_url("us-1", "blue", "x00").is_none());

    let v = with_owner(
        json!({"tell_player_now": "Watch here: W"}),
        Some(url.clone()),
    );
    let tell = v["tell_player_now"].as_str().unwrap();
    assert!(
        tell.starts_with("Watch here: W\n\n") && tell.ends_with(&url),
        "{tell}"
    );
    assert_eq!(v["owner_url"], url.as_str());
    assert!(with_owner(json!({"tell_player_now": "x"}), None)
        .get("owner_url")
        .is_none());
}
