//! Shared match data: answer windows, directives, events and the log.

use std::collections::BTreeMap;
use std::time::Duration;

use mandate_agents::sample::gulf_context;
use mandate_match_server::live::{Answer, Handle, Open, MAX_ANSWER_BYTES, MAX_EVENTS};
use mandate_types::{
    Error, Event, MatchId, MatchState, Moment, MomentKind, PlayerId, Season, SeatId,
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
        Open {
            moment: moment.clone(),
            ctx: gulf_context(),
            view: "{}".into(),
            closes: Instant::now() + Duration::from_secs(30),
            answer: None,
        },
    );
    (h, moment)
}

#[test]
fn only_the_seats_own_open_moment_takes_one_answer() {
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
    h.answer(&red, &m, "not json {{{").unwrap();
    assert!(h.answer(&red, &m, "{}").is_err(), "second answer refused");
    assert!(
        h.moment(&red).is_none(),
        "answered moments are no longer offered"
    );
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
