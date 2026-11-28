//! Share links: the no-setup way to post. Approve opens the platform's own
//! compose page with the approved text filled in, and the human presses Post there.

/// What the client should do with an approved post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareTarget {
    /// Open this URL in the player's browser.
    Open(String),
    /// No share URL exists; put the text on the clipboard.
    Copy(String),
}

/// Platforms that have a share link.
pub const SHARE_PLATFORMS: [&str; 8] = [
    "x", "bluesky", "threads", "linkedin", "reddit", "facebook", "whatsapp", "discord",
];

/// Percent-encode everything except RFC 3986 unreserved characters.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Build the share target for `platform`. `text` is the full approved post
/// (already containing `invite_link`); `invite_link` is used by networks that
/// share a URL rather than text. Returns `None` for an unknown platform.
pub fn share_target(platform: &str, text: &str, invite_link: &str) -> Option<ShareTarget> {
    let t = encode(text);
    let open = |u: String| Some(ShareTarget::Open(u));
    match platform.to_ascii_lowercase().as_str() {
        "x" => open(format!("https://x.com/intent/post?text={t}")),
        "bluesky" => open(format!("https://bsky.app/intent/compose?text={t}")),
        "threads" => open(format!("https://www.threads.net/intent/post?text={t}")),
        "linkedin" => open(format!(
            "https://www.linkedin.com/feed/?shareActive=true&text={t}"
        )),
        "reddit" => open(format!(
            "https://www.reddit.com/submit?url={}&title={t}",
            encode(invite_link)
        )),
        "facebook" => open(format!(
            "https://www.facebook.com/sharer/sharer.php?u={}",
            encode(invite_link)
        )),
        "whatsapp" => open(format!("https://wa.me/?text={t}")),
        "discord" => Some(ShareTarget::Copy(text.to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_reserved_and_unicode() {
        assert_eq!(encode("a b&c=é"), "a%20b%26c%3D%C3%A9");
        assert_eq!(encode("A-z_0.9~"), "A-z_0.9~");
    }

    #[test]
    fn text_cannot_break_out_of_the_query() {
        let Some(ShareTarget::Open(u)) = share_target("x", "hi&text=evil#frag", "l") else {
            panic!()
        };
        assert_eq!(u, "https://x.com/intent/post?text=hi%26text%3Devil%23frag");
    }

    #[test]
    fn every_listed_platform_has_a_target() {
        for p in SHARE_PLATFORMS {
            assert!(
                share_target(p, "hi https://moe.invalid/i/1", "https://moe.invalid/i/1").is_some()
            );
        }
        assert!(share_target("myspace", "hi", "l").is_none());
    }

    #[test]
    fn url_networks_and_copy() {
        let l = "https://moe.invalid/i/1";
        assert_eq!(
            share_target("facebook", "x", l),
            Some(ShareTarget::Open(
                "https://www.facebook.com/sharer/sharer.php?u=https%3A%2F%2Fmoe.invalid%2Fi%2F1"
                    .into()
            ))
        );
        assert_eq!(
            share_target("Discord", "hello", l),
            Some(ShareTarget::Copy("hello".into()))
        );
    }
}
