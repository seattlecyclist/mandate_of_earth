//! Strict input validation. Everything from the network is hostile until it passes here.

/// Normalise and validate an email address. Deliberately stricter than RFC 5322: ASCII only, no quoting.
pub fn email(raw: &str) -> Option<String> {
    let e = raw.trim().to_ascii_lowercase();
    if e.len() > 254 || e.len() < 6 {
        return None;
    }
    let (local, domain) = e.split_once('@')?;
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._%+-".contains(&b));
    let labels: Vec<&str> = domain.split('.').collect();
    let domain_ok = labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|t| t.len() >= 2 && t.bytes().all(|b| b.is_ascii_alphabetic()));
    (local_ok && domain_ok).then_some(e)
}

/// A login token is 43 base64url characters (32 random bytes).
pub fn token_shape(t: &str) -> bool {
    t.len() == 43
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Exactly six ASCII digits.
pub fn code_shape(s: &str) -> bool {
    s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit())
}

/// Match ids are short and plain: letters, digits, `-` and `_`.
pub fn match_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_normalises_good_emails() {
        assert_eq!(
            email("  Mike@Example.COM ").as_deref(),
            Some("mike@example.com")
        );
        assert!(email("a.b+tag@sub.example.org").is_some());
    }

    #[test]
    fn rejects_hostile_emails() {
        for bad in [
            "",
            "no-at",
            "a@b",
            "a@b.c",
            "@x.com",
            "a b@x.com",
            "a@x.com\r\nBcc: evil@x.com",
            "a\0@x.com",
            "a..b@x.com",
            ".a@x.com",
            "a@-x.com",
            "a@x..com",
            "<script>@x.com",
            "a@x.com,b@y.com",
            "ünï@x.com",
            "a@127.0.0.1",
        ] {
            assert!(email(bad).is_none(), "{bad:?}");
        }
        assert!(email(&format!("{}@x.com", "a".repeat(65))).is_none());
        assert!(email(&format!("a@{}.com", "x".repeat(300))).is_none());
    }

    #[test]
    fn token_and_match_id_shapes() {
        assert!(token_shape(&"A".repeat(43)));
        assert!(!token_shape(&"A".repeat(42)));
        assert!(!token_shape(&format!("{}!", "A".repeat(42))));
        assert!(match_id("m_1-x") && !match_id("../etc") && !match_id(""));
    }
}
