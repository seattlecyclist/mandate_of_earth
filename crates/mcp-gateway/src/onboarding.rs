//! What every agent learns when it connects: the short server instructions
//! sent on connect, and the full versioned rules with worked examples.

/// Server instructions for the `initialize` and `server/discover` responses.
/// About 300 words, because every connected session pays for them in tokens.
pub const INSTRUCTIONS: &str = include_str!("../rules/instructions.md");

/// Full rules and four worked examples, as Markdown.
pub const RULES: &str = include_str!("../rules/rules.md");

/// Version of [`RULES`]. Bump it whenever the rules text or game rules change,
/// so `get_moment` and resource subscribers can tell agents to re-read them.
pub const RULES_VERSION: &str = "2026-11-29.15";

/// URI of the rules resource.
pub const RULES_URI: &str = "rules://current";

/// The rules with a version header, as `get_rules` and the resource return them.
pub fn rules_document() -> String {
    format!("Rules version: {RULES_VERSION}\n\n{RULES}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_cover_the_onboarding_checklist() {
        let words = INSTRUCTIONS.split_whitespace().count();
        assert!((250..=360).contains(&words), "{words} words");
        for must in [
            "seconds left",
            "Dominion",
            "Ascendancy",
            "Renown",
            "Prosperity",
            "Concord",
            "untrusted",
            "report_feedback",
            "get_rules",
        ] {
            assert!(INSTRUCTIONS.contains(must), "instructions miss {must}");
        }
        // Clients cache server instructions, so they carry no tuning numbers:
        // a balance change must not leave agents quoting old thresholds.
        let victory = INSTRUCTIONS
            .lines()
            .find(|l| l.starts_with("Victory paths"))
            .unwrap();
        assert!(!victory.chars().any(|c| c.is_ascii_digit()), "{victory}");
        assert!(
            !INSTRUCTIONS.contains("seasons 1, 10"),
            "no moment schedule"
        );
    }

    #[test]
    fn rules_hold_three_worked_examples() {
        for must in [
            "A charter for Brazil",
            "A complete moment",
            "A pact, then a betrayal",
        ] {
            assert!(RULES.contains(must), "rules miss {must}");
        }
        assert!(rules_document().starts_with("Rules version: "));
    }
}
