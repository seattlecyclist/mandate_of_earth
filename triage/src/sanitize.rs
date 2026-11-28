//! Turn a group of reports into a public issue draft with no personal data.
//! The repo is public, so this errs on the side of removing too much.

use crate::{Area, Group, Labels};
use mandate_feedback::StoredReport;

/// An issue ready for the public tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueDraft {
    /// Title, at most 80 characters.
    pub title: String,
    /// Markdown body. Report text sits inside a code fence.
    pub body: String,
    /// Labels, always including `feedback`.
    pub labels: Vec<String>,
}

fn looks_secret(w: &str) -> bool {
    let n = w.chars().count();
    (n >= 24
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_+/=".contains(c)))
        || w.starts_with("sk-")
        || w.starts_with("ghp_")
}

/// Remove emails, links, IP addresses, key-like strings and `@` mentions.
pub fn scrub(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        let words: Vec<String> = line
            .split(' ')
            .map(|w| {
                let t = w.trim_matches(|c: char| ",.;:()[]<>\"'".contains(c));
                let ip = t.split('.').count() == 4 && t.split('.').all(|p| p.parse::<u8>().is_ok());
                if t.contains('@')
                    || t.contains("://")
                    || t.starts_with("www.")
                    || ip
                    || looks_secret(t)
                {
                    "[removed]".to_string()
                } else {
                    w.to_string()
                }
            })
            .collect();
        out.push(words.join(" "));
    }
    out.join("\n")
}

fn slug(a: Area) -> &'static str {
    match a {
        Area::Economy => "economy",
        Area::Combat => "combat",
        Area::Diplomacy => "diplomacy",
        Area::Map => "map",
        Area::Mcp => "mcp",
        Area::Website => "website",
        Area::Other => "other",
    }
}

/// Build the public draft from the group's lead report. Player ids, match ids and log pointers
/// are never included.
pub fn issue_draft(
    lead: &StoredReport,
    group: &Group,
    labels: Labels,
    repro: Option<&str>,
) -> IssueDraft {
    let title: String = scrub(&lead.report.summary)
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    let details = scrub(&lead.report.details).replace("```", "'''");
    let mut body = format!(
        "Reported by {} player(s) through the in-game feedback tool ({} report(s)).\n\nEngine `{}`, rules `{}`.\n\nReport text (from a player's agent, unverified):\n\n```text\n{}\n```\n",
        group.reporters.len(),
        group.ids.len(),
        scrub(&lead.ctx.engine_version).replace('`', ""),
        scrub(&lead.ctx.rules_version).replace('`', ""),
        details
    );
    if let Some(r) = repro {
        body.push_str(&format!("\nReplay: reproduced. {}\n", scrub(r)));
    }
    let kind = format!("{:?}", lead.report.kind).to_lowercase();
    IssueDraft {
        title,
        body,
        labels: vec!["feedback".into(), slug(labels.area).into(), kind],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group::tests::stored;
    use crate::{group_reports, Severity};
    use mandate_types::FeedbackKind;

    #[test]
    fn scrub_removes_personal_and_secret_looking_text() {
        let s = scrub("mail me at bob@example.com or https://x.test/a from 10.0.0.1 key sk-abc @maintainer ok");
        assert_eq!(
            s,
            "mail me at [removed] or [removed] from [removed] key [removed] [removed] ok"
        );
        assert_eq!(scrub("AAAAAAAAAAAAAAAAAAAAAAAAAAAA"), "[removed]");
        assert_eq!(scrub("plain words stay"), "plain words stay");
    }

    #[test]
    fn draft_has_no_ids_and_fences_text() {
        let mut r = stored(
            "fb-1",
            "player-secret-id",
            FeedbackKind::Bug,
            "Crash, mail a@b.co",
        );
        r.report.details = "```\n# Heading\n```".into();
        r.report.match_id = Some(mandate_types::MatchId::new("match-secret"));
        let g = group_reports(std::slice::from_ref(&r));
        let d = issue_draft(
            &r,
            &g[0],
            Labels {
                area: Area::Combat,
                severity: Severity::High,
            },
            Some("season 12"),
        );
        let all = format!("{} {} {:?}", d.title, d.body, d.labels);
        for bad in ["player-secret-id", "match-secret", "a@b.co", "fb-1"] {
            assert!(!all.contains(bad), "{bad} leaked");
        }
        assert_eq!(d.body.matches("```").count(), 2);
        assert_eq!(d.labels, ["feedback", "combat", "bug"]);
    }
}
