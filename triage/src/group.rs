//! Group near-duplicate reports so a maintainer sees one item per problem.

use mandate_feedback::StoredReport;
use mandate_types::{FeedbackId, FeedbackKind, PlayerId};
use std::collections::BTreeSet;

/// Two reports of the same kind are grouped when their word sets overlap at least this much.
const THRESHOLD: f64 = 0.5;

/// Reports about the same problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The oldest report, which names the group.
    pub lead: FeedbackId,
    /// Every report in the group, oldest first.
    pub ids: Vec<FeedbackId>,
    /// Report type shared by the group.
    pub kind: FeedbackKind,
    /// Distinct accounts that reported it.
    pub reporters: BTreeSet<PlayerId>,
}

fn words(r: &StoredReport) -> BTreeSet<String> {
    format!("{} {}", r.report.summary, r.report.details)
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_owned)
        .collect()
}

fn similar(a: &BTreeSet<String>, b: &BTreeSet<String>) -> bool {
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    union > 0.0 && inter / union >= THRESHOLD
}

/// Group reports. Deterministic: input order (oldest first) decides the leads.
pub fn group_reports(reports: &[StoredReport]) -> Vec<Group> {
    let sets: Vec<_> = reports.iter().map(words).collect();
    let mut parent: Vec<usize> = (0..reports.len()).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        if p[i] != i {
            let r = find(p, p[i]);
            p[i] = r;
        }
        p[i]
    }
    for (i, ri) in reports.iter().enumerate() {
        for j in 0..i {
            if ri.report.kind == reports[j].report.kind && similar(&sets[i], &sets[j]) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut root_of: Vec<usize> = Vec::new();
    for (i, r) in reports.iter().enumerate() {
        let root = find(&mut parent, i);
        match root_of.iter().position(|&x| x == root) {
            Some(g) => {
                groups[g].ids.push(r.id.clone());
                groups[g].reporters.insert(r.player.clone());
            }
            None => {
                root_of.push(root);
                groups.push(Group {
                    lead: r.id.clone(),
                    ids: vec![r.id.clone()],
                    kind: r.report.kind,
                    reporters: BTreeSet::from([r.player.clone()]),
                });
            }
        }
    }
    groups
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mandate_types::{FeedbackContext, FeedbackReport, FeedbackStatus};

    pub fn stored(id: &str, player: &str, kind: FeedbackKind, summary: &str) -> StoredReport {
        StoredReport {
            id: FeedbackId::new(id),
            player: PlayerId::new(player),
            report: FeedbackReport {
                kind,
                summary: summary.into(),
                details: String::new(),
                match_id: None,
                season: None,
                moment: None,
            },
            ctx: FeedbackContext {
                client_name: "c".into(),
                client_version: "1".into(),
                engine_version: "e".into(),
                rules_version: "r".into(),
                match_log: None,
            },
            status: FeedbackStatus::Received,
            created: 0,
            merged: 0,
        }
    }

    #[test]
    fn near_duplicates_group_and_others_do_not() {
        let rs = [
            stored(
                "a",
                "p1",
                FeedbackKind::Bug,
                "Assault on a mountain region always fails",
            ),
            stored(
                "b",
                "p2",
                FeedbackKind::Bug,
                "assault on mountain region always fails!",
            ),
            stored(
                "c",
                "p3",
                FeedbackKind::Bug,
                "Treasury shows negative after fund round",
            ),
            stored(
                "d",
                "p4",
                FeedbackKind::Idea,
                "Assault on a mountain region always fails",
            ),
        ];
        let g = group_reports(&rs);
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].ids, [FeedbackId::new("a"), FeedbackId::new("b")]);
        assert_eq!(g[0].reporters.len(), 2);
        assert_eq!(g[0].lead, FeedbackId::new("a"));
    }

    #[test]
    fn grouping_is_transitive_and_deterministic() {
        let rs = [
            stored("a", "p1", FeedbackKind::Bug, "alpha beta gamma delta"),
            stored("b", "p2", FeedbackKind::Bug, "alpha beta gamma epsilon"),
            stored("c", "p3", FeedbackKind::Bug, "beta gamma epsilon zeta"),
        ];
        assert_eq!(group_reports(&rs), group_reports(&rs));
        assert_eq!(group_reports(&rs).len(), 1);
    }
}
