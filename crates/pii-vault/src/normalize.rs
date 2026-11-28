//! Canonical forms of personal data, so the blind index is stable.

use crate::VaultError;

/// Longest email we accept (RFC 5321 path limit).
const MAX_EMAIL: usize = 254;

/// Trim and lowercase an email and do basic shape checks.
///
/// This is not full RFC validation; verification mail proves ownership.
pub fn normalize_email(raw: &str) -> Result<String, VaultError> {
    let e = raw.trim().to_lowercase();
    if e.is_empty() || e.len() > MAX_EMAIL {
        return Err(VaultError::Invalid("email length"));
    }
    if e.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(VaultError::Invalid("email characters"));
    }
    match e.split_once('@') {
        Some((local, domain))
            if !local.is_empty() && domain.contains('.') && !domain.contains('@') =>
        {
            Ok(e)
        }
        _ => Err(VaultError::Invalid("email shape")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalises_case_and_space() {
        assert_eq!(
            normalize_email("  Mike@Example.COM ").unwrap(),
            "mike@example.com"
        );
    }

    #[test]
    fn rejects_bad_shapes() {
        for bad in [
            "",
            "no-at",
            "@x.com",
            "a@nodot",
            "a@b@c.com",
            "a b@c.com",
            "a\n@c.com",
        ] {
            assert!(normalize_email(bad).is_err(), "{bad:?}");
        }
        assert!(normalize_email(&format!("{}@x.com", "a".repeat(260))).is_err());
    }
}
