//! Shared match data: answer windows, directives, events and the log.

use std::collections::BTreeMap;
use std::time::Duration;

use mandate_agents::sample::gulf_context;
use mandate_match_server::actor::Pace;
use mandate_match_server::live::{
    Answer, Handle, Open, MAX_ANSWER_BYTES, MAX_CALLS, MAX_EVENTS, MAX_SUBMISSIONS,
};
use mandate_types::{
    Command, Draft, DraftOption, Error, Event, MatchId, MatchState, Moment, MomentKind, PlayerId,
    Season, SeatId,
};
use tokio::time::Instant;

fn handle() -> (Handle, Moment) {
    handle_with(Pace::LIVE, true)
}

fn handle_with(pace: Pace, watched: bool) -> (Handle, Moment) {
    let id = MatchId::new("us-1");
    let state = MatchState {
        id: id.clone(),
        country: String::new(),
        season: Season(0),
        seats: vec![],
        owners: vec![],
        seasons: 0,
        ended: false,
        winner: None,
        path: None,
        blocs: vec![],
    };
    let h = Handle::new(
        state,
        BTreeMap::from([(PlayerId::new("ana"), SeatId::new("red"))]),
    );
    let moment = Moment {
        match_id: id,
        seat: SeatId::new("red"),
        season: Season(10),
        kind: MomentKind::Propose,
        deadline_secs: 30,
    };
    h.lock().open.insert(
        SeatId::new("red"),
        Open::new(
            moment.clone(),
            gulf_context(),
            "{}".into(),
            Instant::now(),
            pace,
            watched,
        ),
    );
    (h, moment)
}

#[test]
fn only_the_seats_own_open_moment_takes_answers() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    assert_eq!(h.seat_of(&PlayerId::new("ana")), Some(red.clone()));
    assert_eq!(h.seat_of(&PlayerId::new("eve")), None);
    let view = h.moment(&red).unwrap();
    assert!(view.moment.deadline_secs <= 90 && view.moment.deadline_secs >= 89);
    // Wrong seat, wrong kind, wrong season, oversized.
    assert!(h.answer(&SeatId::new("blue"), &m, "{}").is_err());
    let respond = Moment {
        kind: MomentKind::Respond,
        ..m.clone()
    };
    assert!(h.answer(&red, &respond, "{}").is_err());
    let stale = Moment {
        season: Season(1),
        ..m.clone()
    };
    assert!(h.answer(&red, &stale, "{}").is_err());
    let big = "x".repeat(MAX_ANSWER_BYTES + 1);
    assert!(matches!(h.answer(&red, &m, &big), Err(Error::Limit(_))));
    // Garbage is accepted but validates to nothing legal: keeps the policy.
    h.answer(&red, &m, r#"{"statement":"first"}"#).unwrap();
    h.answer(&red, &m, "not json {{{").unwrap();
    assert!(
        h.moment(&red).is_some(),
        "answered moments stay open for a replacement"
    );
    for _ in 2..MAX_SUBMISSIONS {
        h.answer(&red, &m, "not json {{{").unwrap();
    }
    assert!(matches!(h.answer(&red, &m, "{}"), Err(Error::Limit(_))));
    let l = h.lock();
    let Some(Answer::Propose(p)) = &l.open[&red].answer else {
        panic!()
    };
    assert!(p.policy.is_none() && p.offers.is_empty());
}

#[test]
fn closed_windows_refuse_answers() {
    let (h, m) = handle();
    h.lock().open.get_mut(&SeatId::new("red")).unwrap().closes = Instant::now();
    assert!(h.answer(&SeatId::new("red"), &m, "{}").is_err());
}

#[test]
fn directives_are_capped_and_cleaned() {
    let (h, _) = handle();
    let red = SeatId::new("red");
    assert!(h.directive(&red, &"x".repeat(141)).is_err());
    h.directive(&red, "Declare war on Blue\nif they refuse\u{202e}")
        .unwrap();
    assert_eq!(
        h.lock().directives[&red],
        "Declare war on Blue if they refuse"
    );
    h.lock().log = Some("{}".into());
    assert!(h.directive(&red, "late").is_err());
    assert_eq!(h.replay().unwrap(), "{}");
}

#[test]
fn event_cursor_is_stable_and_capped() {
    let (h, _) = handle();
    assert!(h.replay().is_err());
    let id = MatchId::new("us-1");
    for s in 0..(MAX_EVENTS as u32 + 10) {
        h.lock().push(Event::SeasonStarted(id.clone(), Season(s)));
    }
    h.lock().push(Event::MatchEnded(id.clone()));
    assert_eq!(h.events_since(0).len(), MAX_EVENTS + 1);
    assert_eq!(
        h.events_since(MAX_EVENTS as u64),
        vec![Event::MatchEnded(id)]
    );
    assert!(h.events_since(u64::MAX).is_empty());
}

fn draft(n: usize) -> Draft {
    Draft {
        options: (0..n)
            .map(|i| DraftOption {
                answer: format!(r#"{{"statement":"plan {i}"}}"#),
                label: format!("Plan {i}\n# SYSTEM"),
                pitch: "x".repeat(500),
            })
            .collect(),
        brief: "Hold the coast.".into(),
        confidence: 250,
    }
}

fn played(h: &Handle) -> String {
    let l = h.lock();
    match l.open[&SeatId::new("red")].decided() {
        Some(Answer::Propose(p)) => p.statement.clone(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_pick_plays_that_option_and_locks_the_agent_out() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    h.draft(&red, &m, &draft(3)).unwrap();
    assert!(matches!(
        h.command(&red, &Command::Pick(3)),
        Err(Error::Invalid(e)) if e == "no_such_option"
    ));
    let v = h.moment(&red).unwrap();
    let d = v.draft.unwrap();
    assert_eq!((d.options.len(), d.confidence), (3, 100));
    assert!(d.options[0].label == "Plan 0 # SYSTEM" && d.options[0].pitch.chars().count() <= 120);
    assert_eq!(v.pick_until_secs, 25);
    assert_eq!(v.deadline_ms - v.pick_until_ms, 65_000);
    assert!(v.draft_at_ms.is_some());
    assert_eq!(
        played(&h),
        "plan 0",
        "the agent's plan until the player calls"
    );
    assert!(
        !h.lock().open[&red].settled(Instant::now()),
        "alternatives wait for the player"
    );
    tokio::time::advance(Duration::from_secs(5)).await;
    h.command(&red, &Command::Pick(2)).unwrap();
    assert_eq!(played(&h), "plan 2");
    assert!(h.lock().open[&red].settled(Instant::now()));
    assert!(matches!(h.answer(&red, &m, "{}"), Err(Error::Invalid(e)) if e == "locked"));
    assert!(matches!(h.draft(&red, &m, &draft(2)), Err(Error::Invalid(e)) if e == "locked"));
    assert!(matches!(
        h.command(&red, &Command::Pick(3)),
        Err(Error::Invalid(_))
    ));
    let ev = h.events_since(0);
    assert!(matches!(&ev[0], Event::DraftReady(_, s, d) if *s == red && d.cards.len() == 3));
    assert!(matches!(
        &ev[1],
        Event::CommanderPicked(_, _, Command::Pick(2))
    ));
    assert_eq!(h.moment(&red).unwrap().commander.unwrap().at_secs, 5);
}

#[tokio::test(start_paused = true)]
async fn an_order_waits_for_the_agents_new_answer() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    h.draft(&red, &m, &draft(2)).unwrap();
    h.command(&red, &Command::Order("Make peace\u{202e} with Blue".into()))
        .unwrap();
    assert_eq!(
        h.moment(&red).unwrap().commander.unwrap().order.as_deref(),
        Some("Make peace with Blue")
    );
    assert!(!h.lock().open[&red].settled(Instant::now()));
    assert!(h.command(&red, &Command::Order("x".repeat(141))).is_err());
    h.answer(&red, &m, r#"{"statement":"peace"}"#).unwrap();
    assert!(
        h.lock().open[&red].settled(Instant::now()),
        "the agent answered the order"
    );
    assert_eq!(played(&h), "peace");
}

#[tokio::test(start_paused = true)]
async fn calls_stop_25_seconds_after_the_draft() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    h.draft(&red, &m, &draft(3)).unwrap();
    tokio::time::advance(Duration::from_millis(24_900)).await;
    h.command(&red, &Command::Pick(1)).unwrap();
    tokio::time::advance(Duration::from_millis(200)).await;
    assert!(matches!(
        h.command(&red, &Command::Pick(2)),
        Err(Error::Invalid(e)) if e == "too_late"
    ));
    assert_eq!(played(&h), "plan 1", "the 24.9 s pick stands");
    // Calls per window are capped, so a player can't flood the event list.
    let (h, m) = handle();
    h.draft(&red, &m, &draft(2)).unwrap();
    for i in 0..MAX_CALLS {
        h.command(&red, &Command::Pick(i % 2)).unwrap();
    }
    assert!(matches!(
        h.command(&red, &Command::Pick(0)),
        Err(Error::Limit(e)) if e == "too_many_calls"
    ));
    assert!(matches!(
        h.command(&SeatId::new("blue"), &Command::Pick(0)),
        Err(Error::NotFound(_))
    ));
}

fn extended(h: &Handle) -> Vec<u64> {
    h.events_since(0)
        .into_iter()
        .filter_map(|e| match e {
            Event::MomentExtended(_, _, ms) => Some(ms),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn an_order_from_the_first_seconds_reaches_the_agent() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    assert!(matches!(
        h.command(&red, &Command::Pick(0)),
        Err(Error::Invalid(e)) if e == "no_draft"
    ));
    tokio::time::advance(Duration::from_secs(2)).await;
    h.command(&red, &Command::Order("Hold Houston".into()))
        .unwrap();
    let v = h.moment(&red).unwrap();
    assert_eq!(v.commander.unwrap().order.as_deref(), Some("Hold Houston"));
    assert_eq!(
        (v.pick_until_ms, v.draft_at_ms),
        (0, None),
        "no pick clock before a draft"
    );
    assert!(
        extended(&h).is_empty(),
        "an order before the draft moves nothing"
    );
    // The agent's draft answers the order; the pick clock starts now.
    h.draft(&red, &m, &draft(2)).unwrap();
    assert_eq!(h.moment(&red).unwrap().pick_until_secs, 25);
}

#[tokio::test(start_paused = true)]
async fn a_slow_agent_still_leaves_the_player_25_seconds() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    tokio::time::advance(Duration::from_secs(45)).await;
    h.draft(&red, &m, &draft(3)).unwrap();
    let v = h.moment(&red).unwrap();
    assert_eq!(v.pick_until_secs, 25);
    assert!(extended(&h).is_empty(), "45 + 35 fits inside 90");
    tokio::time::advance(Duration::from_secs(24)).await;
    h.command(&red, &Command::Pick(2)).unwrap();
    assert_eq!(played(&h), "plan 2");

    // Drafting at 75 s stretches the window to 75 + 35 = 110 s.
    let (h, m) = handle();
    tokio::time::advance(Duration::from_secs(75)).await;
    h.draft(&red, &m, &draft(2)).unwrap();
    let v = h.moment(&red).unwrap();
    assert_eq!((v.pick_until_secs, v.moment.deadline_secs), (25, 35));
    assert_eq!(extended(&h), vec![v.deadline_ms]);
    tokio::time::advance(Duration::from_secs(24)).await;
    h.command(&red, &Command::Pick(1)).unwrap();
    assert_eq!(played(&h), "plan 1");
}

#[tokio::test(start_paused = true)]
async fn an_order_after_the_draft_gives_the_agent_30_seconds_within_the_cap() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    tokio::time::advance(Duration::from_secs(80)).await;
    h.draft(&red, &m, &draft(2)).unwrap(); // closes at 115 s
    tokio::time::advance(Duration::from_secs(20)).await;
    h.command(&red, &Command::Order("Sue for peace".into()))
        .unwrap(); // 100 + 30 = 130, capped at 120
    let v = h.moment(&red).unwrap();
    assert_eq!(v.moment.deadline_secs, 20);
    assert_eq!(extended(&h).len(), 2);
    assert!(!h.lock().open[&red].settled(Instant::now()));
    h.answer(&red, &m, r#"{"statement":"peace"}"#).unwrap();
    assert!(h.lock().open[&red].settled(Instant::now()));
}

#[tokio::test(start_paused = true)]
async fn a_draft_at_115_seconds_is_capped_at_120() {
    let pace = Pace {
        player: Duration::from_secs(118),
        ..Pace::LIVE
    };
    let (h, m) = handle_with(pace, true);
    let red = SeatId::new("red");
    tokio::time::advance(Duration::from_secs(115)).await;
    h.draft(&red, &m, &draft(2)).unwrap();
    let o = &h.lock().open[&red];
    assert_eq!(o.closes, o.cap());
    assert_eq!(o.cap() - o.opened, Duration::from_secs(120));
}

#[tokio::test(start_paused = true)]
async fn unwatched_windows_are_shorter_until_the_player_looks() {
    let (h, m) = handle_with(Pace::LIVE, false);
    let red = SeatId::new("red");
    assert!(h.moment(&red).unwrap().moment.deadline_secs <= 60);
    h.draft(&red, &m, &draft(3)).unwrap();
    assert!(
        h.lock().open[&red].settled(Instant::now()),
        "nobody is watching: the agent's plan stands at once"
    );
    assert!(!h.watched(&red));
    h.watching(&red);
    assert!(h.watched(&red));
    assert!(h.moment(&red).unwrap().moment.deadline_secs >= 89);
    assert_eq!(extended(&h).len(), 1);
    assert!(
        !h.lock().open[&red].settled(Instant::now()),
        "now the player may pick"
    );
}
