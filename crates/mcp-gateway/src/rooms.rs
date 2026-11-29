//! Private rooms: a host opens one, shares its link, friends join by code, and
//! the host starts it. Texts the agent hands its player, and refusal codes.

use mandate_types::Error;

/// The friends' page for a private room.
pub const ROOM_PAGE: &str = "https://mandateofearth.com/r/";

/// A room code as the player typed it: upper case, spaces and dashes dropped.
/// `None` unless 6 to 16 letters and digits remain.
pub fn clean_code(raw: &str) -> Option<String> {
    let c: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let ok = (6..=16).contains(&c.len()) && c.chars().all(|c| c.is_ascii_alphanumeric());
    ok.then_some(c)
}

/// The room page friends open.
pub fn room_url(code: &str) -> String {
    format!("{ROOM_PAGE}{code}")
}

/// What friends say to their own Claude to join.
pub fn join_line(code: &str) -> String {
    format!("Join Mandate of Earth private room {code}")
}

/// Text the player can paste into a message or email to friends.
pub fn invite_text(code: &str) -> String {
    format!(
        "Join my Mandate of Earth private room: {}\nIn Claude, add the Mandate of Earth connector and say: \"{}\".",
        room_url(code),
        join_line(code)
    )
}

/// The message the host's agent sends its player first: the link on its own line.
pub fn tell_host(code: &str, closes_in_mins: u64) -> String {
    format!(
        "Your private room is open. Send this link to your friends (it stays open {closes_in_mins} minutes):\n\n{}\n\nThey open it, add the Mandate of Earth connector to Claude, and say \"{}\". Tell me to start when they are in; empty seats get house agents.",
        room_url(code),
        join_line(code)
    )
}

/// Refusal text with a leading code the agent (and the lobby view) can read.
pub fn refusal(e: &Error) -> String {
    match e {
        Error::NotFound(m) if m == "unknown" => {
            "wrong_code: no private room has that code; check the code with your player".into()
        }
        Error::NotFound(m) if m == "closed" => {
            "closed: that room has closed or already started; ask the host for a new link".into()
        }
        Error::Limit(m) if m == "one_open_room" => "one_open_room: you already host an open private room; share its link, or start it with start_room".into(),
        Error::Limit(m) if m.contains("full") => "room_full: all four seats are taken".into(),
        Error::Forbidden(_) => {
            "not_host: you host no open private room; create one with create_private_room".into()
        }
        Error::Limit(m) => format!("limit: {m}"),
        Error::Invalid(m) => format!("invalid: {m}"),
        e => format!("refused: {e}"),
    }
}
