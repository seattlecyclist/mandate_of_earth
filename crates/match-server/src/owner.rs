//! The owner coaching view (Gemini playtest idea #6): a private page for the
//! human whose agent plays a seat, with the seat's charter, live policy, the
//! agent's latest private reason, threat alerts, and a one-line directive
//! box. Opened with a per-seat owner token from the join; nothing here ever
//! reaches the public spectate feed.
//!
//! The token is stateless: "o" and 48 hex digits of a deterministic Ed25519
//! signature over the match and seat under its own domain, so it survives a
//! handover or restart with nothing stored, cannot be made without the log
//! key, and is compared in constant time.

use std::collections::{BTreeSet, VecDeque};

use mandate_engine::game::Match;
use mandate_engine::policy::{ActionKind, Policy};
use mandate_types::{Happening, MatchState, SeatId};
use serde_json::{json, Value};

use crate::rooms::Charter;

/// Alerts kept per seat, newest last.
pub const MAX_ALERTS: usize = 12;
/// Directives an owner may send in one match.
pub const MAX_NOTES: u16 = 60;
/// An owner link keeps working this long after its match ends.
pub const AFTER_END_SECS: u64 = 3_600;
/// Victory paths in [`mandate_types::PublicBloc::progress`] order.
pub const PATHS: [&str; 5] = ["dominion", "ascendancy", "renown", "prosperity", "concord"];
/// A rival this far along a path (permille) raises a `close_rival` alert.
pub const CLOSE_PERMILLE: u16 = 750;

/// Compare two strings in time that depends only on their lengths.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The owner's last directive, and how it reached the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Cleaned text.
    pub text: String,
    /// Seasons completed when it was sent.
    pub season: u32,
    /// Sent while a moment was open, as a Red Phone order.
    pub order: bool,
}

/// What one player seat's owner sees. Private.
#[derive(Debug, Clone, Default)]
pub struct OwnerSeat {
    /// `{brief, pledges, risk}` from the join.
    pub charter: Value,
    /// `{weights, targets, war_plan}`, refreshed after every season.
    pub policy: Value,
    /// The agent's latest private reason (cleaned and capped by the validator).
    pub reason: String,
    /// `{kind, season, text}`, newest last.
    pub alerts: VecDeque<Value>,
    /// The latest directive.
    pub note: Option<Note>,
    /// Directives sent so far.
    pub notes: u16,
    /// Each pledge by key and whether it is kept so far.
    pub pledges: Vec<(String, bool)>,
    /// (rival seat index, path) pairs already warned about.
    pub warned: BTreeSet<(usize, usize)>,
}

impl OwnerSeat {
    /// A seat's owner data at the start.
    pub fn new(charter: Option<&Charter>) -> OwnerSeat {
        OwnerSeat {
            charter: match charter {
                Some(c) => json!({"brief": c.charter, "pledges": c.pledges, "risk": c.risk}),
                None => Value::Null,
            },
            ..OwnerSeat::default()
        }
    }

    /// Add an alert, keeping the newest [`MAX_ALERTS`].
    pub fn alert(&mut self, kind: &str, season: u32, text: String) {
        if self.alerts.len() >= MAX_ALERTS {
            self.alerts.pop_front();
        }
        self.alerts
            .push_back(json!({"kind": kind, "season": season, "text": text}));
    }
}

const KINDS: [(ActionKind, &str); 6] = [
    (ActionKind::Invest, "invest"),
    (ActionKind::Link, "link"),
    (ActionKind::Fortify, "fortify"),
    (ActionKind::Found, "found"),
    (ActionKind::Care, "care"),
    (ActionKind::Military, "military"),
];

/// A policy as the owner reads it: weights by action, region names, war plan.
pub fn policy_view(m: &Match, p: &Policy) -> Value {
    let name = |r: &u16| {
        m.map()
            .regions
            .get(*r as usize)
            .map(|x| x.name.clone())
            .unwrap_or_default()
    };
    let weights: serde_json::Map<String, Value> = KINDS
        .iter()
        .map(|(k, n)| {
            let w = p.weights.get(*k as usize).map_or(0.0, |w| w.to_f64());
            (n.to_string(), json!((w * 100.0).round() / 100.0))
        })
        .collect();
    let fronts: Vec<String> = p.fronts.iter().map(name).collect();
    let hold: Vec<String> = p.hold.iter().map(name).collect();
    let war_plan = match (fronts.is_empty(), hold.is_empty()) {
        (true, true) => Value::Null,
        (false, true) => json!(format!("Attack {}", fronts.join(", "))),
        (true, false) => json!(format!("Hold {}", hold.join(", "))),
        (false, false) => json!(format!(
            "Attack {}; hold {}",
            fronts.join(", "),
            hold.join(", ")
        )),
    };
    json!({
        "weights": weights,
        "targets": p.targets.iter().map(name).collect::<Vec<_>>(),
        "war_plan": war_plan,
    })
}

/// The public name of a seat in `st`, or its colour.
fn who(st: &MatchState, s: &SeatId) -> String {
    st.blocs
        .iter()
        .find(|b| &b.seat == s)
        .map(|b| b.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| s.0.clone())
}

/// Alerts for seat `b` from one season: what happened publicly, regions it
/// lost (`before` holds each region's owner before the season), and rivals
/// newly close to a win.
pub fn season_alerts(
    o: &mut OwnerSeat,
    b: usize,
    season: u32,
    m: &Match,
    st: &MatchState,
    news: &[Happening],
    before: &[u8],
) {
    let me = crate::bridge::seat(b);
    let region = |t: &mandate_types::TerritoryId| {
        m.map()
            .regions
            .iter()
            .find(|r| &r.id == t)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| t.0.clone())
    };
    let s = m.state();
    let capital = s.blocs.get(b).map(|x| x.capital);
    let capital_id = capital.and_then(|c| m.map().regions.get(c as usize).map(|r| r.id.clone()));
    for n in news {
        match n {
            Happening::War { by, on } if on == &me => {
                o.alert(
                    "war_declared",
                    season,
                    format!("{} declared war on you", who(st, by)),
                );
            }
            Happening::War { by, on } if by == &me => {
                o.alert(
                    "war_declared",
                    season,
                    format!("Your agent declared war on {}", who(st, on)),
                );
            }
            Happening::Offer { from, to, kind, .. } if to == &me => {
                let kind = kind.replace('_', " ");
                o.alert(
                    "offer_received",
                    season,
                    format!("{} offers you {kind}", who(st, from)),
                );
            }
            Happening::Assault {
                by, to, won: false, ..
            } if by != &me && Some(to) == capital_id.as_ref() => {
                o.alert(
                    "capital_threatened",
                    season,
                    format!("{} attacked your capital {}", who(st, by), region(to)),
                );
            }
            _ => {}
        }
    }
    let lost: Vec<usize> = s
        .regions
        .iter()
        .enumerate()
        .filter(|(i, r)| before.get(*i) == Some(&(b as u8)) && r.owner != b as u8)
        .map(|(i, _)| i)
        .collect();
    for i in lost.iter().take(3) {
        let name = &m.map().regions[*i].name;
        let taker = crate::bridge::seat(s.regions[*i].owner as usize);
        o.alert(
            "region_lost",
            season,
            format!("{} took {name}", who(st, &taker)),
        );
    }
    if lost.len() > 3 {
        o.alert(
            "region_lost",
            season,
            format!("and {} more regions", lost.len() - 3),
        );
    }
    for (r, bloc) in st.blocs.iter().enumerate() {
        if bloc.seat == me || !bloc.alive {
            continue;
        }
        for (p, &v) in bloc.progress.iter().enumerate() {
            if v >= CLOSE_PERMILLE && o.warned.insert((r, p)) {
                o.alert(
                    "close_rival",
                    season,
                    format!(
                        "{} is {}% of the way to a {} win",
                        who(st, &bloc.seat),
                        v / 10,
                        PATHS[p]
                    ),
                );
            }
        }
    }
}

/// Each of bloc `b`'s pledges by key (as the join names them) and whether it
/// is kept so far; final once the match has ended.
pub fn pledges(m: &Match, b: usize) -> Vec<(String, bool)> {
    use mandate_engine::score::Pledge;
    let Some(bloc) = m.state().blocs.get(b) else {
        return Vec::new();
    };
    bloc.charter
        .pledges
        .iter()
        .map(|p| match p {
            Pledge::KeepEveryPact => ("keep_every_pact".to_string(), bloc.record.broken == 0),
            Pledge::NeverDeclareWar => ("never_declare_war".to_string(), !bloc.declared_war),
            Pledge::NoRegionBelow { wellbeing } => {
                (format!("no_region_below_W{wellbeing}"), !bloc.fell_below)
            }
        })
        .collect()
}

/// The path seat `me` is furthest along, as `{path, pct}`.
pub fn best_path(st: &MatchState, me: &SeatId) -> Value {
    st.blocs
        .iter()
        .find(|b| &b.seat == me)
        .and_then(|b| {
            b.progress
                .iter()
                .enumerate()
                .max_by_key(|(_, v)| **v)
                .map(|(p, v)| json!({"path": PATHS[p], "pct": v / 10}))
        })
        .unwrap_or(Value::Null)
}
