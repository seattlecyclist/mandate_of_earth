//! Match and house logs (see [`crate::obs`] for the format). The watcher ticks
//! the match server and follows each started match's public event stream:
//! `match` lines for start, seasons and the end (winner, path, how every
//! moment was decided, read from the signed log), and `moment` lines when a
//! player's moment opens and closes. `house` lines come from a [`House`]
//! wrapper: one per model call, with latency, cost and token counts.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mandate_agents::persona::Persona;
use mandate_house_proxy::backend::{BackendError, Response};
use mandate_house_proxy::{Backend, Model, Usage};
use mandate_match_server::house::House;
use mandate_match_server::server::{now, MatchServer};
use mandate_types::services::{HouseModel, MatchService};
use mandate_types::{Event, MatchId, MomentKind, SeatId, SeatKind};

use crate::obs::line;

/// Player answers the MCP layer saw, by (match, seat, round), with when they came.
type Key = (String, String, &'static str);
static ANSWERS: Mutex<Option<HashMap<Key, Instant>>> = Mutex::new(None);

/// Note that a player's agent answered its open moment (called by the MCP layer).
/// `round` is `propose` (submit_moment) or `respond` (answer_offers).
pub fn note_answer(match_id: &str, seat: &str, round: &'static str) {
    if let Ok(mut a) = ANSWERS.lock() {
        a.get_or_insert_with(HashMap::new).insert(
            (match_id.to_owned(), seat.to_owned(), round),
            Instant::now(),
        );
    }
}

fn take_answer(match_id: &str, seat: &str, round: &'static str) -> Option<Instant> {
    let mut a = ANSWERS.lock().ok()?;
    a.as_mut()?
        .remove(&(match_id.to_owned(), seat.to_owned(), round))
}

fn secs(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64())
}

/// One followed match.
struct Watch {
    cursor: u64,
    kinds: HashMap<String, SeatKind>,
    opened: HashMap<String, (Instant, u32, &'static str)>,
    ended: Option<u32>,
}

/// Tick the match server about once a second and log what its matches do.
/// Replaces [`MatchServer::run`].
///
/// Ticking and watching run on the blocking pool: an ended match's log is
/// read from the log store, a blocking Postgres client that panics on an
/// async worker. A panic in one step is logged and the loop carries on, so
/// rooms never stop starting.
pub async fn run(matches: MatchServer) {
    let mut w = Watcher::default();
    let mut last_tick: Option<Instant> = None;
    loop {
        let due = last_tick.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if due {
            last_tick = Some(Instant::now());
        }
        let m = matches.clone();
        w = match tokio::task::spawn_blocking(move || {
            if due {
                m.tick(now());
            }
            w.step(&m);
            w
        })
        .await
        {
            Ok(w) => w,
            Err(e) => {
                eprintln!("moe-server: watcher step failed ({e}); carrying on");
                Watcher::default()
            }
        };
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Every match the watcher follows, whichever path started it.
#[derive(Default)]
pub struct Watcher {
    live: BTreeMap<MatchId, Watch>,
    /// Matches already given a start line, so a match whose log never shows
    /// is not started twice. Pruned to the running set.
    seen: HashSet<MatchId>,
}

/// What one [`Watcher::step`] saw start and end.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Matches given a `start` line.
    pub started: Vec<MatchId>,
    /// Matches given an `end` line.
    pub ended: Vec<MatchId>,
}

impl Watcher {
    /// Pick up newly running matches (room ticks and play now alike), then
    /// log each followed match's new events.
    pub fn step(&mut self, matches: &MatchServer) -> Step {
        let mut out = Step::default();
        let running = matches.running();
        for id in &running {
            if self.seen.insert(id.clone()) {
                self.live.insert(id.clone(), start(matches, id));
                out.started.push(id.clone());
            }
        }
        self.seen
            .retain(|id| running.contains(id) || self.live.contains_key(id));
        self.live.retain(|id, w| {
            let keep = follow(matches, id, w);
            if !keep {
                out.ended.push(id.clone());
            }
            keep
        });
        out
    }
}

fn start(matches: &MatchServer, id: &MatchId) -> Watch {
    let kinds: HashMap<String, SeatKind> = matches
        .state(id)
        .map(|s| {
            s.seats
                .into_iter()
                .map(|(seat, k, _)| (seat.0, k))
                .collect()
        })
        .unwrap_or_default();
    let mut seats: Vec<String> = kinds
        .iter()
        .map(|(s, k)| format!("{s}:{}", kind(*k)))
        .collect();
    seats.sort();
    line(
        "match",
        &[
            ("event", &"start"),
            ("match", &id.0),
            ("seats", &seats.join(",")),
        ],
    );
    Watch {
        cursor: 0,
        kinds,
        opened: HashMap::new(),
        ended: None,
    }
}

/// The answer round a moment belongs to; only these two open for players.
fn round(k: MomentKind) -> &'static str {
    match k {
        MomentKind::Respond => "respond",
        _ => "propose",
    }
}

fn kind(k: SeatKind) -> &'static str {
    match k {
        SeatKind::PlayerMcp => "player",
        SeatKind::House => "house",
        SeatKind::Autopilot => "autopilot",
    }
}

/// Log new events; `false` once the match has ended and its summary is out.
fn follow(matches: &MatchServer, id: &MatchId, w: &mut Watch) -> bool {
    let events = matches.events_since(id, w.cursor).unwrap_or_default();
    w.cursor += events.len() as u64;
    for e in events {
        match e {
            Event::SeasonStarted(_, s) => {
                line(
                    "match",
                    &[("event", &"season"), ("match", &id.0), ("season", &s.0)],
                );
            }
            Event::MomentOpened(m) => {
                let round = round(m.kind);
                w.opened
                    .insert(m.seat.0.clone(), (Instant::now(), m.deadline_secs, round));
                line(
                    "moment",
                    &[
                        ("event", &"open"),
                        ("match", &id.0),
                        ("seat", &m.seat.0),
                        ("season", &m.season.0),
                        ("round", &round),
                        ("deadline_s", &m.deadline_secs),
                    ],
                );
            }
            Event::MomentExtended(_, seat, deadline_ms) => extended(id, &seat, deadline_ms, w),
            Event::MomentClosed(_, seat) => closed(id, &seat, w),
            Event::MatchEnded(_) => w.ended = Some(0),
            _ => {}
        }
    }
    match w.ended {
        None => true,
        // The signed log lands just after the end event; wait up to ~15 s for it.
        Some(n) => match matches.replay(id) {
            Ok(log) => {
                end(id, &log);
                false
            }
            Err(_) if n < 60 => {
                w.ended = Some(n + 1);
                true
            }
            Err(_) => {
                line(
                    "match",
                    &[("event", &"end"), ("match", &id.0), ("log", &"missing")],
                );
                false
            }
        },
    }
}

/// A Red Phone draft or order moved the seat's deadline: log it and keep the
/// new window length (seconds from open) for the closed line.
fn extended(id: &MatchId, seat: &SeatId, deadline_ms: u64, w: &mut Watch) {
    let Some((opened, deadline, _)) = w.opened.get_mut(&seat.0) else {
        return;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let left = Duration::from_millis(deadline_ms.saturating_sub(now_ms));
    *deadline = (opened.elapsed() + left).as_secs() as u32;
    line(
        "moment",
        &[
            ("event", &"extended"),
            ("match", &id.0),
            ("seat", &seat.0),
            ("deadline_s", &*deadline),
            ("left_s", &secs(left)),
        ],
    );
}

fn closed(id: &MatchId, seat: &SeatId, w: &mut Watch) {
    // House seats get a `house` line per call instead.
    let Some((opened, deadline, round)) = w.opened.remove(&seat.0) else {
        return;
    };
    let answered =
        take_answer(&id.0, &seat.0, round).filter(|t| *t + Duration::from_secs(1) >= opened);
    // A Red Phone pick or order during this window.
    let commanded =
        take_answer(&id.0, &seat.0, "command").filter(|t| *t + Duration::from_secs(1) >= opened);
    let (source, after) = match (answered, commanded) {
        (Some(t), _) => ("player", secs(t.saturating_duration_since(opened))),
        (None, Some(t)) => ("commander", secs(t.saturating_duration_since(opened))),
        (None, None) => ("deadline", deadline.to_string()),
    };
    let player = w.kinds.get(&seat.0).map_or("-", |k| kind(*k));
    line(
        "moment",
        &[
            ("event", &"closed"),
            ("match", &id.0),
            ("seat", &seat.0),
            ("kind", &player),
            ("round", &round),
            ("source", &source),
            ("after_s", &after),
        ],
    );
}

/// The end line, from the signed log: winner, path and each seat's moment sources.
fn end(id: &MatchId, log: &str) {
    let body = serde_json::from_str::<serde_json::Value>(log)
        .ok()
        .and_then(|v| v.get("body")?.as_str().map(str::to_owned))
        .and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok())
        .unwrap_or_default();
    let seats = body["seats"].as_array().cloned().unwrap_or_default();
    let seat_name = |i: u64| {
        seats
            .get(i as usize)
            .and_then(|s| s["seat"].as_str())
            .unwrap_or("-")
    };
    let o = &body["outcome"];
    let winner = o["winner"]
        .as_u64()
        .or_else(|| body["standings"][0]["bloc"].as_u64());
    let path = o["path"].as_str().unwrap_or("score").to_lowercase();
    let mut tally: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    let mut cost = 0u64;
    for m in body["moments"].as_array().into_iter().flatten() {
        let (s, src) = (
            m["seat"].as_str().unwrap_or("-"),
            m["source"].as_str().unwrap_or("-"),
        );
        *tally
            .entry(s.into())
            .or_default()
            .entry(src.into())
            .or_default() += 1;
        cost += m["cost_micros"].as_u64().unwrap_or(0);
    }
    let moments: Vec<String> = tally
        .iter()
        .map(|(s, t)| {
            let parts: Vec<String> = t.iter().map(|(k, n)| format!("{k}{n}")).collect();
            format!("{s}:{}", parts.join("/"))
        })
        .collect();
    let personas: Vec<String> = seats
        .iter()
        .filter_map(|s| {
            Some(format!(
                "{}:{}",
                s["seat"].as_str()?,
                s["persona"].as_str()?
            ))
        })
        .collect();
    line(
        "match",
        &[
            ("event", &"end"),
            ("match", &id.0),
            ("winner", &winner.map_or("-", seat_name)),
            ("path", &path),
            (
                "season",
                &o["season"].as_u64().map_or("-".into(), |s| s.to_string()),
            ),
            ("moments", &moments.join(",")),
            ("personas", &personas.join(",")),
            ("house_usd", &format!("{:.4}", cost as f64 / 1e6)),
            ("build", &body["build"].as_str().unwrap_or("-")),
        ],
    );
}

thread_local! {
    /// Usage of the last model call on this thread; the house model reads it right after.
    static USAGE: Cell<Option<Usage>> = const { Cell::new(None) };
}

/// A backend that remembers each call's token usage for the `house` line.
pub struct Metered(pub Arc<dyn Backend>);

impl Backend for Metered {
    fn call(&self, model: Model, prompt: &str, max_out: u32) -> Result<Response, BackendError> {
        let r = self.0.call(model, prompt, max_out);
        USAGE.with(|u| u.set(r.as_ref().ok().map(|r| r.usage)));
        r
    }
}

/// Wraps the house so every model call writes a `house` line.
pub struct LoggedHouse(pub Arc<dyn House>);

impl House for LoggedHouse {
    fn model(&self, m: &MatchId, seat: &SeatId, p: Persona) -> Option<Box<dyn HouseModel + Send>> {
        let inner = self.0.model(m, seat, p)?;
        Some(Box::new(LoggedModel {
            inner,
            match_id: m.0.clone(),
            seat: seat.0.clone(),
            persona: p.key(),
        }))
    }
    fn fund_left(&self) -> u64 {
        self.0.fund_left()
    }
}

struct LoggedModel {
    inner: Box<dyn HouseModel + Send>,
    match_id: String,
    seat: String,
    persona: &'static str,
}

impl HouseModel for LoggedModel {
    fn complete(&self, prompt: &str) -> mandate_types::Result<(String, u64)> {
        USAGE.with(|u| u.set(None));
        let t = Instant::now();
        let r = self.inner.complete(prompt);
        let u = USAGE.with(|u| u.take()).unwrap_or_default();
        let (outcome, cost) = match &r {
            Ok((_, c)) => ("model".to_owned(), *c),
            // A limit or backend error: the reason is a fixed label, never model text.
            Err(e) => (format!("scripted:{e}"), 0),
        };
        line(
            "house",
            &[
                ("match", &self.match_id),
                ("seat", &self.seat),
                ("persona", &self.persona),
                ("outcome", &outcome),
                ("ms", &t.elapsed().as_millis()),
                ("usd", &format!("{:.4}", cost as f64 / 1e6)),
                ("in", &u.input),
                ("out", &u.output),
                ("cache_read", &u.cache_read),
                ("cache_write", &u.cache_write),
            ],
        );
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;
    impl Backend for Fixed {
        fn call(&self, _: Model, _: &str, _: u32) -> Result<Response, BackendError> {
            Ok(Response {
                text: "{}".into(),
                usage: Usage {
                    input: 120,
                    output: 30,
                    cache_read: 900,
                    cache_write: 0,
                },
            })
        }
    }

    #[test]
    fn metered_backend_hands_usage_to_the_same_thread() {
        let b = Metered(Arc::new(Fixed));
        assert!(b.call(Model::Haiku, "p", 10).is_ok());
        assert_eq!(
            USAGE.with(|u| u.take()).map(|u| (u.input, u.output)),
            Some((120, 30))
        );
    }

    #[test]
    fn house_call_through_the_proxy_reports_usage() {
        use mandate_match_server::house::ProxyHouse;
        let proxy = mandate_house_proxy::HouseProxy::new(
            mandate_house_proxy::Config::default(),
            Arc::new(Metered(Arc::new(Fixed))),
        );
        let house = LoggedHouse(Arc::new(ProxyHouse(proxy)));
        let model = house
            .model(
                &MatchId::new("us-1"),
                &SeatId::new("blue"),
                Persona::Steward,
            )
            .unwrap();
        // Writes: info house match=us-1 seat=blue persona=steward outcome=model ... in=120 out=30
        assert!(model.complete("prompt").is_ok());
        assert_eq!(USAGE.with(|u| u.take()), None);
    }

    #[test]
    fn an_extension_moves_the_seat_deadline_and_a_command_counts_as_commander() {
        let mut w = Watch {
            cursor: 0,
            kinds: HashMap::from([("red".into(), SeatKind::PlayerMcp)]),
            opened: HashMap::from([("red".into(), (Instant::now(), 60, "propose"))]),
            ended: None,
        };
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let (id, seat) = (MatchId::new("m-ext"), SeatId::new("red"));
        extended(&id, &seat, now_ms + 95_000, &mut w);
        let d = w.opened["red"].1;
        assert!((94..=95).contains(&d), "deadline {d}");
        // Another seat's extension is ignored.
        extended(&id, &SeatId::new("blue"), now_ms + 1_000, &mut w);
        assert_eq!(w.opened.len(), 1);
        note_answer("m-ext", "red", "command");
        closed(&id, &seat, &mut w);
        assert!(w.opened.is_empty());
        assert!(
            take_answer("m-ext", "red", "command").is_none(),
            "taken by the close"
        );
    }

    #[test]
    fn answers_are_taken_once() {
        note_answer("m1", "red", "propose");
        assert!(take_answer("m1", "red", "respond").is_none());
        assert!(take_answer("m1", "red", "propose").is_some());
        assert!(take_answer("m1", "red", "propose").is_none());
    }
}
