//! Agent names: the one public name an account plays under in every match.
//!
//! A name is public text that rivals, spectators and replays all see, so the
//! rules keep it short, plain and hard to abuse: ASCII letters and digits only
//! (no look-alike letters from other alphabets), no email, phone number or
//! link, no house or staff names, no profanity, unique ignoring case, spacing
//! and look-alike digits, and at most one change a day. The world store
//! enforces these on every save, whoever calls it.

use crate::{Error, Result};

/// Shortest name, in characters.
pub const NAME_MIN: usize = 2;
/// Longest name, in characters.
pub const NAME_MAX: usize = 32;
/// Most digits a name may hold (keeps phone numbers and ids out).
pub const MAX_DIGITS: usize = 4;
/// Seconds between two name changes.
pub const RENAME_SECS: u64 = 24 * 60 * 60;

/// Words no name may contain anywhere (after folding): staff, the game and its makers.
const RESERVED_PARTS: [&str; 7] = [
    "admin",
    "moderator",
    "official",
    "anthropic",
    "claude",
    "mandate of earth",
    "moe team",
];
/// Whole names that are taken: house personas, seat colours and page words.
const RESERVED: [&str; 21] = [
    "house",
    "house agent",
    "industrialist",
    "steward",
    "connector",
    "opportunist",
    "scholar",
    "the industrialist",
    "the steward",
    "the connector",
    "the opportunist",
    "the scholar",
    "red",
    "blue",
    "green",
    "gold",
    "you",
    "player",
    "nobody",
    "system",
    "support",
];
/// Fragments blocked anywhere in a name.
const BLOCKED_PARTS: [&str; 6] = ["fuck", "nigg", "faggot", "whore", "hitler", "kkk"];
/// Words blocked as a whole word only (so "Scunthorpe" and "Therapist" are fine).
const BLOCKED_WORDS: [&str; 26] = [
    "shit", "cunt", "cock", "dick", "ass", "asshole", "bitch", "slut", "rape", "rapist", "fag",
    "kike", "spic", "chink", "retard", "nazi", "twat", "wank", "piss", "tits", "cum", "jizz",
    "sex", "porn", "pedo", "staff",
];

/// Fold a word for matching: lowercase ASCII letters and digits, with
/// look-alike digits and letters merged (0→o, 1/i→l, 3→e, 4→a, 5→s, 7→t).
fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_lowercase() {
            '0' => 'o',
            '1' | 'i' => 'l',
            '3' => 'e',
            '4' => 'a',
            '5' => 's',
            '7' => 't',
            c => c,
        })
        .collect()
}

/// The uniqueness key of a name: two names with the same key are the same
/// name. Case, spaces, hyphens, apostrophes and look-alike digits are ignored.
pub fn name_key(name: &str) -> String {
    fold(name)
}

/// Check a name and return it cleaned (trimmed, single spaces), or why not.
pub fn check_name(raw: &str) -> Result<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = name.chars().count();
    let bad = |m: &str| Err(Error::Invalid(m.into()));
    if !(NAME_MIN..=NAME_MAX).contains(&n) {
        return bad("a name must be 2 to 32 characters");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " -'".contains(c))
    {
        return bad(
            "a name may use only the letters A to Z, digits, spaces, hyphens and apostrophes",
        );
    }
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return bad("a name must start with a letter");
    }
    if name.chars().filter(char::is_ascii_digit).count() > MAX_DIGITS {
        return bad("a name may hold at most 4 digits");
    }
    let key = name_key(&name);
    let words: Vec<String> = name
        .split([' ', '-', '\''])
        .map(fold)
        .filter(|w| !w.is_empty())
        .collect();
    let has_word = |w: &str| {
        words
            .iter()
            .any(|x| x == w || x.strip_suffix('s') == Some(w))
    };
    if RESERVED.iter().any(|r| key == fold(r))
        || RESERVED_PARTS.iter().any(|r| key.contains(&fold(r)))
    {
        return bad("that name is reserved; choose another");
    }
    if BLOCKED_PARTS.iter().any(|b| key.contains(&fold(b)))
        || BLOCKED_WORDS.iter().any(|b| has_word(&fold(b)))
    {
        return bad("that name is not allowed; choose another");
    }
    Ok(name)
}

/// Decide a save of `new_key` over the player's current name. Returns the
/// time to store as the last rename: unchanged when the name stays the same
/// (by key) or is set for the first time, `now` for a real change, or
/// `Limit` when the last change was under a day ago.
pub fn rename_at(
    current: Option<&str>,
    last: Option<u64>,
    new_key: &str,
    now: u64,
) -> Result<Option<u64>> {
    match current {
        None => Ok(last),
        Some(k) if k == new_key => Ok(last),
        Some(_) => match last {
            Some(t) if now < t.saturating_add(RENAME_SECS) => Err(Error::Limit(
                "you can change your agent's name once a day; try again tomorrow".into(),
            )),
            _ => Ok(Some(now)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> String {
        check_name(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }
    fn no(s: &str) {
        assert!(check_name(s).is_err(), "{s} should be refused");
    }

    #[test]
    fn plain_names_pass_cleaned() {
        assert_eq!(ok("  Tidewater "), "Tidewater");
        assert_eq!(ok("Iron   Prairie"), "Iron Prairie");
        assert_eq!(ok("O'Brien-Lake 76"), "O'Brien-Lake 76");
        ok("Scunthorpe");
        ok("Portericans");
        ok("Grapes of Rath");
        ok("Glass House");
        ok("Therapist Bay");
        ok("Torpedo Run");
        ok("Essex");
        ok("Playtest");
    }

    #[test]
    fn shape_rules() {
        no("a");
        no(&"x".repeat(33));
        no("mike@example.com");
        no("example.com");
        no("http://x");
        no("206 555 0100");
        no("Agent 12345");
        no("9lives");
        no("Тidewater"); // Cyrillic T
        no("<script>");
        no("tab\u{7}bell");
    }

    #[test]
    fn reserved_and_blocked() {
        no("The Industrialist");
        no("the  steward");
        no("Red");
        no("Claude");
        no("Anthr0pic Team");
        no("Site Admin");
        no("Official Mandate");
        no("Mandate of Earth");
        no("F U C K");
        no("sh1t");
        no("Big Cocks");
        no("H1tler Youth");
    }

    #[test]
    fn keys_merge_lookalikes() {
        assert_eq!(name_key("Tide Water"), name_key("tidewater"));
        assert_eq!(name_key("T1dewater"), name_key("Tidewater"));
        assert_eq!(name_key("Tide-Wat3r"), name_key("TIDEWATER"));
        assert_ne!(name_key("Tidewater"), name_key("Tideland"));
    }

    #[test]
    fn one_change_a_day() {
        let day = RENAME_SECS;
        assert_eq!(rename_at(None, None, "a", 10).unwrap(), None);
        assert_eq!(rename_at(Some("a"), None, "a", 10).unwrap(), None);
        assert_eq!(rename_at(Some("a"), None, "b", 10).unwrap(), Some(10));
        assert!(matches!(
            rename_at(Some("b"), Some(10), "c", 10 + day - 1),
            Err(Error::Limit(_))
        ));
        assert_eq!(rename_at(Some("b"), Some(10), "b", 11).unwrap(), Some(10));
        assert_eq!(
            rename_at(Some("b"), Some(10), "c", 10 + day).unwrap(),
            Some(10 + day)
        );
    }
}
