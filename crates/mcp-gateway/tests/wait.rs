//! get_moment's long poll: agents wait in the tool call, never in a shell.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mandate_mcp_gateway::MoeServer;
use mandate_types::services::MatchService;
use mandate_types::{
    Commander, Error, Event, MatchId, MatchState, Moment, MomentKind, MomentView, PlayerId, Result,
    Season, SeatId,
};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    NotStarted,
    Open(u32),
    Between,
    Ended,
}

struct Game {
    phase: Mutex<Phase>,
    ordered: Mutex<bool>,
}

impl Game {
    fn new(p: Phase) -> Arc<Game> {
        Arc::new(Game {
            phase: Mutex::new(p),
            ordered: Mutex::new(false),
        })
    }
    fn set(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
    }
}

impl MatchService for Game {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        Ok(MatchState {
            id: id.clone(),
            season: Season(3),
            seats: vec![
                (SeatId::new("red"), mandate_types::SeatKind::PlayerMcp, None),
                (SeatId::new("blue"), mandate_types::SeatKind::House, None),
            ],
            owners: vec![
                (
                    mandate_types::TerritoryId::new("houston"),
                    Some(SeatId::new("red")),
                ),
                (
                    mandate_types::TerritoryId::new("dallas"),
                    Some(SeatId::new("red")),
                ),
                (
                    mandate_types::TerritoryId::new("tulsa"),
                    Some(SeatId::new("blue")),
                ),
            ],
            seasons: 40,
            ended: *self.phase.lock().unwrap() == Phase::Ended,
            winner: Some(SeatId::new("red")),
            path: Some("dominion".into()),
            blocs: vec![
                bloc("red", 1, [300, 200, 100, 600, 0]),
                bloc("gold", 2, [100, 400, 905, 0, 0]),
            ],
        })
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn pledges(&self, _: &MatchId, seat: &SeatId) -> Result<Vec<(String, bool)>> {
        Ok(vec![(format!("keep_every_pact for {}", seat.0), true)])
    }
    fn events_since(&self, _: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![])
    }
    fn seat_of(&self, id: &MatchId, _: &PlayerId) -> Result<Option<SeatId>> {
        Ok((id.0 != "us-gone").then(|| SeatId::new("red")))
    }
    fn replay(&self, id: &MatchId) -> Result<String> {
        match id.0 == "us-gone" {
            true => Ok("{}".into()),
            false => Err(Error::NotFound(id.0.clone())),
        }
    }
    fn moment(&self, id: &MatchId, seat: &SeatId) -> Result<Option<MomentView>> {
        let season = match *self.phase.lock().unwrap() {
            Phase::NotStarted => return Err(Error::NotFound(id.0.clone())),
            Phase::Open(s) => s,
            Phase::Between | Phase::Ended => return Ok(None),
        };
        let m = Moment {
            match_id: id.clone(),
            seat: seat.clone(),
            season: Season(season),
            kind: MomentKind::Propose,
            deadline_secs: 30,
        };
        let mut v = MomentView::new(m, r#"{"context":{},"digest":{}}"#.into());
        if *self.ordered.lock().unwrap() {
            v.commander = Some(Commander {
                pick: None,
                order: Some("Take Baton Rouge".into()),
                at_secs: 5,
            });
        }
        Ok(Some(v))
    }
}

fn bloc(seat: &str, place: u8, progress: [u16; 5]) -> mandate_types::PublicBloc {
    mandate_types::PublicBloc {
        seat: SeatId::new(seat),
        name: format!("{seat} capital"),
        place,
        score: 100,
        capital: mandate_types::TerritoryId::new("x"),
        home_capital: mandate_types::TerritoryId::new("x"),
        progress,
        path_notes: vec![format!("prosperity: {seat} streak 0 of 3")],
        stages: 2,
        prosperity_streak: 0,
        renown: 10,
        alive: true,
        at_war: vec![],
        kind: mandate_types::SeatKind::House,
        agent: None,
        persona: None,
        capital_name: String::new(),
        regions: 0,
        land_pct: 0,
    }
}

async fn connect(svc: Arc<Game>) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(svc)
        .with_dev_player(PlayerId::new("p1"));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(c).await.unwrap()
}

async fn call(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> Value {
    let p = CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    let r: CallToolResult = c.call_tool(p).await.unwrap();
    assert_eq!(r.is_error, Some(false), "{name}: {:?}", r.content);
    let t = serde_json::to_value(&r.content).unwrap()[0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    serde_json::from_str(&t).unwrap()
}

fn moment(wait: u32) -> Value {
    json!({"match_id": "us-1", "wait_secs": wait})
}

#[tokio::test]
async fn before_the_start_get_moment_says_so_instead_of_failing() {
    let c = connect(Game::new(Phase::NotStarted)).await;
    let v = call(&c, "get_moment", moment(0)).await;
    assert_eq!(v["open"], false);
    assert_eq!(v["started"], false);
    assert!(v["note"].as_str().unwrap().contains("wait_secs 40"), "{v}");
    assert_eq!(
        v["watch_url"], "https://mandateofearth.com/board/?match=us-1&seat=red",
        "the watch link marks the player's seat"
    );
}

#[tokio::test]
async fn a_waiting_call_returns_as_soon_as_the_match_starts() {
    let g = Game::new(Phase::NotStarted);
    let c = connect(g.clone()).await;
    let later = g.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        later.set(Phase::Open(1));
    });
    let t = Instant::now();
    let v = call(&c, "get_moment", moment(30)).await;
    assert_eq!(v["season"], 2, "{v}");
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
}

#[tokio::test]
async fn after_answering_the_wait_skips_that_moment_until_the_next_opens() {
    let g = Game::new(Phase::Open(4));
    let c = connect(g.clone()).await;
    let sub =
        json!({"match_id": "us-1", "policy": {"weights": {"invest": 1}}, "statement": "We build."});
    let r = call(&c, "submit_moment", sub).await;
    assert!(r["next"].as_str().unwrap().contains("wait_secs 40"), "{r}");

    // Without a wait the open moment still shows, as before.
    assert_eq!(call(&c, "get_moment", moment(0)).await["season"], 5);
    // With one, the answered moment is skipped until the wait runs out.
    let t = Instant::now();
    let v = call(&c, "get_moment", moment(2)).await;
    assert_eq!(v["already_answered"], true, "{v}");
    assert!(t.elapsed() >= Duration::from_millis(1900));

    // A Red Phone order after the answer wakes the agent on the same moment.
    *g.ordered.lock().unwrap() = true;
    let v = call(&c, "get_moment", moment(5)).await;
    assert_eq!(v["season"], 5, "{v}");

    // And the next moment ends the wait.
    g.set(Phase::Between);
    let later = g.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800)).await;
        later.set(Phase::Open(5));
    });
    let v = call(&c, "get_moment", moment(10)).await;
    assert_eq!(v["season"], 6, "{v}");
}

#[tokio::test]
async fn the_end_of_the_match_ends_the_wait() {
    let g = Game::new(Phase::Between);
    let c = connect(g.clone()).await;
    let v = call(&c, "get_moment", moment(1)).await;
    assert_eq!(v["open"], false);
    assert!(v["note"].as_str().unwrap().contains("wait_secs"), "{v}");
    g.set(Phase::Ended);
    let t = Instant::now();
    let v = call(&c, "get_moment", moment(30)).await;
    assert_eq!(
        (v["ended"].clone(), v["winner"].clone()),
        (json!(true), json!("red"))
    );
    assert!(t.elapsed() < Duration::from_secs(2));
    // The ended answer carries the summary the agent debriefs from.
    let sum = &v["summary"];
    assert_eq!(sum["turning_points"][0]["kind"], "victory", "{v}");
    assert_eq!(sum["score"][0]["colour"], "red");
    assert_eq!(
        sum["pledges"],
        json!([{"colour": "red", "pledge": "keep_every_pact for red", "kept": true}]),
        "only the caller's own seat's pledges"
    );
}

#[tokio::test]
async fn a_match_put_away_after_its_end_still_reads_as_ended() {
    let c = connect(Game::new(Phase::Between)).await;
    let v = call(&c, "get_moment", json!({"match_id": "us-gone"})).await;
    assert_eq!(
        (v["status"].clone(), v["ended"].clone()),
        (json!("ended"), json!(true))
    );
}

#[tokio::test]
async fn the_moment_shows_the_race_and_warns_of_a_rival_close_to_winning() {
    let c = connect(Game::new(Phase::Open(12))).await;
    let v = call(&c, "get_moment", moment(0)).await;
    let race = v["race"].as_array().unwrap();
    assert_eq!(race[0]["seat"], "red");
    assert_eq!(race[0]["you"], true);
    assert_eq!(
        (race[0]["path"].clone(), race[0]["progress"].clone()),
        (json!("prosperity"), json!(0.6))
    );
    assert_eq!(race[1]["progress_by_path"]["renown"], 0.905);
    assert_eq!(race[0]["path_notes"][0], "prosperity: red streak 0 of 3");
    let threat = v["threat"].as_str().unwrap();
    assert!(
        threat.starts_with("gold (gold capital) is 91% of the way to Renown"),
        "{threat}"
    );
    // My own progress is never a threat to me.
    let (_, t) =
        mandate_mcp_gateway::race::race(&[bloc("red", 1, [900, 0, 0, 0, 0])], &SeatId::new("red"));
    assert!(t.is_none());
}

#[tokio::test]
async fn a_late_answer_says_what_to_do_next() {
    let c = connect(Game::new(Phase::Between)).await;
    let args = json!({"match_id": "us-1", "answers": []});
    let p = CallToolRequestParams::new("answer_offers")
        .with_arguments(args.as_object().unwrap().clone());
    let r = c.call_tool(p).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    let text = serde_json::to_string(&r.content).unwrap();
    assert!(text.contains("get_moment with wait_secs 40"), "{text}");
}

#[test]
fn a_wait_is_capped() {
    assert_eq!(
        mandate_mcp_gateway::wait::wanted(999),
        Duration::from_secs(40)
    );
    assert_eq!(mandate_mcp_gateway::wait::wanted(5), Duration::from_secs(5));
}
