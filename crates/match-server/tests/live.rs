//! Shared match data: answer windows, directives, events and the log.

use std::collections::BTreeMap;
use std::time::Duration;

use mandate_agents::sample::gulf_context;
use mandate_match_server::live::{
    Answer, Handle, Open, MAX_ANSWER_BYTES, MAX_CALLS, MAX_EVENTS, MAX_SUBMISSIONS,
};
use mandate_types::{
    Command, Draft, DraftOption, Error, Event, MatchId, MatchState, Moment, MomentKind, PlayerId,
    Season, SeatId,
};
use tokio::time::Instant;

fn handle() -> (Handle, Moment) {
    let id = MatchId::new("us-1");
    let state = MatchState {
        id: id.clone(),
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
            Instant::now() + Duration::from_secs(30),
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
    assert!(view.moment.deadline_secs <= 30 && view.moment.deadline_secs >= 29);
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
    assert!(matches!(
        h.command(&red, &Command::Pick(1)),
        Err(Error::Invalid(e)) if e == "no_such_option"
    ));
    h.draft(&red, &m, &draft(3)).unwrap();
    let v = h.moment(&red).unwrap();
    let d = v.draft.unwrap();
    assert_eq!((d.options.len(), d.confidence), (3, 100));
    assert!(d.options[0].label == "Plan 0 # SYSTEM" && d.options[0].pitch.chars().count() <= 120);
    assert_eq!(v.pick_until_secs, 20);
    assert!(v.deadline_ms - v.pick_until_ms == 10_000);
    assert_eq!(
        played(&h),
        "plan 0",
        "the agent's plan until the player calls"
    );
    assert!(
        !h.lock().open[&red].settled(),
        "alternatives wait for the player"
    );
    tokio::time::advance(Duration::from_secs(5)).await;
    h.command(&red, &Command::Pick(2)).unwrap();
    assert_eq!(played(&h), "plan 2");
    assert!(h.lock().open[&red].settled());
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
    assert!(!h.lock().open[&red].settled());
    assert!(h.command(&red, &Command::Order("x".repeat(141))).is_err());
    h.answer(&red, &m, r#"{"statement":"peace"}"#).unwrap();
    assert!(
        h.lock().open[&red].settled(),
        "the agent answered the order"
    );
    assert_eq!(played(&h), "peace");
}

#[tokio::test(start_paused = true)]
async fn calls_stop_at_two_thirds_of_the_window() {
    let (h, m) = handle();
    let red = SeatId::new("red");
    h.draft(&red, &m, &draft(3)).unwrap();
    tokio::time::advance(Duration::from_millis(19_900)).await;
    h.command(&red, &Command::Pick(1)).unwrap();
    tokio::time::advance(Duration::from_millis(200)).await;
    assert!(matches!(
        h.command(&red, &Command::Pick(2)),
        Err(Error::Invalid(e)) if e == "too_late"
    ));
    assert_eq!(played(&h), "plan 1", "the 19.9 s pick stands");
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
