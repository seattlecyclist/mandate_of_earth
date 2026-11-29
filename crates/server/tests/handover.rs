//! Match ownership moves between processes through a Postgres lock. Runs when
//! `MOE_SERVER_TEST_DATABASE_URL` is set (any scratch database).

use std::time::{Duration, Instant};

use mandate_server::handover;

#[test]
fn a_new_process_asks_the_owner_to_hand_over_and_takes_the_lock_when_it_lets_go() {
    let Ok(url) = std::env::var("MOE_SERVER_TEST_DATABASE_URL") else {
        eprintln!("MOE_SERVER_TEST_DATABASE_URL unset: skipped");
        return;
    };
    let old = handover::take(&url, "old").unwrap();
    let asked = old.requested();
    assert!(!*asked.borrow(), "nobody has asked yet");

    let u = url.clone();
    let started = Instant::now();
    let new = std::thread::spawn(move || handover::take(&u, "new").map(|o| (o, Instant::now())));

    // The owner sees the request within a second or two.
    let mut asked = asked;
    let t = Instant::now();
    while !*asked.borrow_and_update() {
        assert!(t.elapsed() < Duration::from_secs(5), "request never seen");
        std::thread::sleep(Duration::from_millis(50));
    }
    // The new process waits while the old one drains.
    std::thread::sleep(Duration::from_millis(600));
    assert!(!new.is_finished(), "the lock is still held");
    let let_go = Instant::now();
    old.release();
    let (new, got) = new.join().unwrap().unwrap();
    assert!(got >= let_go, "taken only after release");
    assert!(got - let_go < Duration::from_secs(2));
    assert!(
        !*new.requested().borrow(),
        "an old request is not a new one"
    );
    eprintln!("handover took {:?} end to end", got - started);
    new.release();
}
