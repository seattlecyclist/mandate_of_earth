//! Drafts: the text an agent proposes for its owner to approve.
//!
//! A draft is a fixed template, one line the agent already wrote, and the
//! game's own invite link. Nothing else may be in it: no other links, no
//! mentions. [`validate`] is the same check the server runs before it will show
//! an owner an ask or accept an edited text.

use mandate_types::{Error, Result};

/// Decides whether text is fit to appear in public (the slur filter shared with public statements).
pub trait ContentFilter: Send + Sync {
    /// True if the text may be shown.
    fn allows(&self, text: &str) -> bool;
}

/// Filter that allows everything; for tests.
#[derive(Debug, Default)]
pub struct AllowAll;

impl ContentFilter for AllowAll {
    fn allows(&self, _: &str) -> bool {
        true
    }
}

/// Longest post each network takes, in characters. Unknown networks get 280.
pub fn max_len(platform: &str) -> usize {
    match platform.to_ascii_lowercase().as_str() {
        "bluesky" => 300,
        "threads" => 500,
        "linkedin" => 3000,
        _ => 280,
    }
}

/// Make the agent's line safe to embed: one line, no control characters, trimmed.
pub fn clean_line(line: &str) -> String {
    line.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Compose a post: `{intro} {agent line} {invite link}`.
pub fn compose(intro: &str, agent_line: &str, invite_link: &str) -> String {
    let line = clean_line(agent_line);
    if line.is_empty() {
        format!("{intro} {invite_link}")
    } else {
        format!("{intro} {line} {invite_link}")
    }
}

/// Check a post, including one the owner edited. It must contain the invite
/// link exactly once and nothing else that looks like a link or a mention.
pub fn validate(
    platform: &str,
    text: &str,
    invite_link: &str,
    filter: &dyn ContentFilter,
) -> Result<()> {
    let bad = |m: &str| Err(Error::Invalid(m.into()));
    if text.matches(invite_link).count() != 1 {
        return bad("post must contain the invite link exactly once");
    }
    let rest = text.replace(invite_link, " ").to_ascii_lowercase();
    if rest.contains("://") || rest.contains("www.") || rest.contains("t.co/") {
        return bad("only the game's invite link may appear");
    }
    if rest.contains('@') {
        return bad("posts may not mention people");
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return bad("control characters are not allowed");
    }
    if text.chars().count() > max_len(platform) {
        return bad("post is too long for this network");
    }
    if !filter.allows(text) {
        return bad("post was blocked by the content filter");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: &str = "https://mandateofearth.com/i/abc";

    struct Deny;
    impl ContentFilter for Deny {
        fn allows(&self, t: &str) -> bool {
            !t.contains("badword")
        }
    }

    #[test]
    fn composed_draft_validates() {
        let t = compose(
            "I'm playing Mandate of Earth.",
            "Brazil is mine.\n\tCome.",
            L,
        );
        assert_eq!(
            t,
            format!("I'm playing Mandate of Earth. Brazil is mine. Come. {L}")
        );
        assert!(validate("x", &t, L, &AllowAll).is_ok());
    }

    #[test]
    fn rejects_extra_links_mentions_and_missing_link() {
        assert!(validate("x", "hi", L, &AllowAll).is_err());
        assert!(validate("x", &format!("{L} {L}"), L, &AllowAll).is_err());
        assert!(validate("x", &format!("see http://evil.invalid {L}"), L, &AllowAll).is_err());
        assert!(validate("x", &format!("go to www.evil.invalid {L}"), L, &AllowAll).is_err());
        assert!(validate("x", &format!("hey @bob {L}"), L, &AllowAll).is_err());
    }

    #[test]
    fn length_and_filter() {
        let long = format!("{} {L}", "a".repeat(300));
        assert!(validate("x", &long, L, &AllowAll).is_err());
        assert!(validate("linkedin", &long, L, &AllowAll).is_ok());
        assert!(validate("x", &format!("badword {L}"), L, &Deny).is_err());
    }

    #[test]
    fn agent_line_cannot_smuggle_a_link() {
        let t = compose("Playing.", "visit https://evil.invalid now", L);
        assert!(validate("x", &t, L, &AllowAll).is_err());
    }
}
