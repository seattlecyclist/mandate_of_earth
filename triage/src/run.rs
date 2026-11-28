//! One triage pass: group, label, replay bugs, decide what may go public, update statuses.

use crate::{group_reports, issue_draft, Group, IssueDraft, Labeller, Labels};
use mandate_feedback::{StoredReport, TriageSource};
use mandate_types::{FeedbackKind, FeedbackReport, FeedbackStatus, Result};

/// Result of replaying a reported match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replay {
    /// The engine showed the reported behaviour; the text says what.
    Reproduced(String),
    /// The replay ran and did not show it.
    NotReproduced,
    /// No log, or no replayer yet.
    Unavailable,
}

/// Replays a match log to check a bug report. The engine provides the real one.
pub trait Replayer {
    /// Replay `match_log` and check `report` against it.
    fn replay(&self, match_log: &str, report: &FeedbackReport) -> Replay;
}

/// Stand-in until the engine replayer exists.
#[derive(Debug, Default)]
pub struct NoReplay;

impl Replayer for NoReplay {
    fn replay(&self, _: &str, _: &FeedbackReport) -> Replay {
        Replay::Unavailable
    }
}

/// Non-bug groups go public only when this many different players sent them.
pub const MIN_REPORTERS: usize = 3;

/// What one group came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The group.
    pub group: Group,
    /// Its labels.
    pub labels: Labels,
    /// Replay result for bugs with a log.
    pub replay: Replay,
    /// A public issue, when the group qualifies.
    pub issue: Option<IssueDraft>,
}

/// Triage every pending report. Every report becomes `Triaged`; the lead's reporter is told
/// whether the group will be published.
pub fn run_once<S: TriageSource>(
    store: &S,
    labeller: &dyn Labeller,
    replayer: &dyn Replayer,
) -> Result<Vec<Outcome>> {
    let pending = store.pending()?;
    let mut out = Vec::new();
    for g in group_reports(&pending) {
        let lead: &StoredReport = pending
            .iter()
            .find(|r| r.id == g.lead)
            .expect("lead is pending");
        let labels = labeller.label(lead);
        let replay = match (&lead.ctx.match_log, lead.report.kind) {
            (Some(log), FeedbackKind::Bug) => replayer.replay(log, &lead.report),
            _ => Replay::Unavailable,
        };
        let (qualifies, repro) = match (&replay, lead.report.kind) {
            (Replay::Reproduced(t), FeedbackKind::Bug) => (true, Some(t.as_str())),
            (_, FeedbackKind::Bug | FeedbackKind::Abuse) => (false, None),
            _ => (g.reporters.len() >= MIN_REPORTERS, None),
        };
        let issue = qualifies.then(|| issue_draft(lead, &g, labels, repro));
        for id in &g.ids {
            let note = (issue.is_some() && *id == g.lead)
                .then(|| "queued for the public tracker".to_string());
            store.set_status(id, FeedbackStatus::Triaged, note)?;
        }
        out.push(Outcome {
            group: g,
            labels,
            replay,
            issue,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuleLabeller;
    use mandate_feedback::MemoryStore;
    use mandate_types::services::FeedbackStore;
    use mandate_types::{FeedbackContext, PlayerId};

    struct Always(Replay);
    impl Replayer for Always {
        fn replay(&self, _: &str, _: &FeedbackReport) -> Replay {
            self.0.clone()
        }
    }

    fn send(s: &MemoryStore, p: &str, kind: FeedbackKind, summary: &str, log: bool) {
        let p = PlayerId::new(p);
        s.set_consent(&p, true).unwrap();
        let r = FeedbackReport {
            kind,
            summary: summary.into(),
            details: String::new(),
            match_id: None,
            season: None,
            moment: None,
        };
        let c = FeedbackContext {
            client_name: "c".into(),
            client_version: "1".into(),
            engine_version: "e1".into(),
            rules_version: "r1".into(),
            match_log: log.then(|| "log://m1".to_string()),
        };
        s.submit(&p, r, c).unwrap();
    }

    #[test]
    fn reproduced_bug_is_published_and_players_are_told() {
        let s = MemoryStore::new("https://x.test/c");
        send(
            &s,
            "p1",
            FeedbackKind::Bug,
            "assault on mountain region fails",
            true,
        );
        let o = run_once(
            &s,
            &RuleLabeller,
            &Always(Replay::Reproduced("season 12".into())),
        )
        .unwrap();
        assert!(o[0].issue.is_some());
        assert!(s.pending().unwrap().is_empty());
        let u = s.updates_since(&PlayerId::new("p1"), 0).unwrap();
        assert_eq!(u[0].status, FeedbackStatus::Triaged);
        assert!(u[0].note.is_some());
    }

    #[test]
    fn unreproduced_bug_and_lone_idea_stay_private() {
        let s = MemoryStore::new("https://x.test/c");
        send(&s, "p1", FeedbackKind::Bug, "assault fails", true);
        send(
            &s,
            "p2",
            FeedbackKind::Idea,
            "add more colours to the map",
            false,
        );
        let o = run_once(&s, &RuleLabeller, &NoReplay).unwrap();
        assert!(o.iter().all(|x| x.issue.is_none()));
    }

    #[test]
    fn idea_from_three_players_is_published() {
        let s = MemoryStore::new("https://x.test/c");
        for p in ["a", "b", "c"] {
            send(
                &s,
                p,
                FeedbackKind::Idea,
                "add a ceasefire offer with tribute",
                false,
            );
        }
        let o = run_once(&s, &RuleLabeller, &NoReplay).unwrap();
        assert_eq!(o.len(), 1);
        assert!(o[0].issue.is_some());
    }
}
