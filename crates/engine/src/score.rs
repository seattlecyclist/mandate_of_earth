//! Charters, scoring and placings (spec §8 "The charter" and "Scoring and rating").
//! `score = 0.40·G + 0.25·Wb + 0.20·Rs + 0.15·Pk`, with G scaled by the risk dial.

use crate::fixed::Fx;
use crate::state::State;
use crate::victory::{Outcome, Path};

/// Pledges the engine can check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Pledge {
    /// Never leave or break a pact.
    KeepEveryPact,
    /// No region of ours ever ends a season below this wellbeing.
    NoRegionBelow {
        /// Wellbeing floor, 0 to 100.
        wellbeing: u8,
    },
    /// Never declare a war.
    NeverDeclareWar,
}

/// The measurable part of a player's charter. The brief stays with the agent.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Charter {
    /// Up to three pledges.
    pub pledges: Vec<Pledge>,
    /// Risk dial, 1 to 5. Scales the growth term.
    pub risk: u8,
}

impl Default for Charter {
    fn default() -> Self {
        Charter {
            pledges: Vec::new(),
            risk: 3,
        }
    }
}

impl Charter {
    /// Clamp to the allowed shape.
    pub fn validated(mut self) -> Charter {
        self.pledges.dedup();
        self.pledges.truncate(3);
        for p in &mut self.pledges {
            if let Pledge::NoRegionBelow { wellbeing } = p {
                *wellbeing = (*wellbeing).min(100);
            }
        }
        self.risk = self.risk.clamp(1, 5);
        self
    }
}

/// One bloc's result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Standing {
    /// Bloc index.
    pub bloc: u8,
    /// 1-based placing.
    pub place: u8,
    /// Total score.
    pub score: Fx,
    /// Growth vs the do-nothing baseline, in percent (risk-scaled).
    pub growth: Fx,
    /// Wellbeing change, points, less a fairness penalty.
    pub wellbeing: Fx,
    /// Share of possible shock losses avoided, percent.
    pub resilience: Fx,
    /// Pledges kept, percent (50 with none).
    pub pledges: Fx,
    /// How it won, for the winner of an early victory.
    pub victory: Option<Path>,
}

/// Pledges kept so far.
pub fn pledges_kept(s: &State, b: usize) -> (usize, usize) {
    let bloc = &s.blocs[b];
    let kept = bloc
        .charter
        .pledges
        .iter()
        .filter(|p| match p {
            Pledge::KeepEveryPact => bloc.record.broken == 0,
            Pledge::NoRegionBelow { .. } => !bloc.fell_below,
            Pledge::NeverDeclareWar => !bloc.declared_war,
        })
        .count();
    (kept, bloc.charter.pledges.len())
}

/// End of season: note pledge breaches that depend on state.
pub fn watch_pledges(s: &mut State) {
    for b in 0..s.blocs.len() {
        let floor = s.blocs[b].charter.pledges.iter().find_map(|p| match p {
            Pledge::NoRegionBelow { wellbeing } => Some(Fx::int(*wellbeing as i64)),
            _ => None,
        });
        if let Some(f) = floor {
            if s.regions
                .iter()
                .any(|r| r.owner as usize == b && r.wellbeing < f)
            {
                s.blocs[b].fell_below = true;
            }
        }
    }
}

/// Population-weighted wellbeing of a bloc.
pub fn weighted_wellbeing(s: &State, b: usize) -> Fx {
    let (mut sum, mut pop) = (Fx::ZERO, Fx::ZERO);
    for r in s.regions.iter().filter(|r| r.owner as usize == b) {
        let w = r.population / Fx::int(1000);
        sum += r.wellbeing * w;
        pop += w;
    }
    sum / pop.max(Fx(1))
}

/// Gap between the best and worst wellbeing among a bloc's regions.
pub fn wellbeing_spread(s: &State, b: usize) -> Fx {
    let ws = s
        .regions
        .iter()
        .filter(|r| r.owner as usize == b)
        .map(|r| r.wellbeing);
    let (lo, hi) = ws.fold((None::<Fx>, None::<Fx>), |(lo, hi), w| {
        (
            Some(lo.map_or(w, |l| l.min(w))),
            Some(hi.map_or(w, |h| h.max(w))),
        )
    });
    hi.unwrap_or_default() - lo.unwrap_or_default()
}

/// Score every bloc and rank them. `baseline[b]` is bloc b's output in the do-nothing run at this season.
pub fn standings(s: &State, baseline: &[Fx], outcome: Option<Outcome>) -> Vec<Standing> {
    let hundred = Fx::int(100);
    let mut out: Vec<Standing> = (0..s.blocs.len())
        .map(|b| {
            let bloc = &s.blocs[b];
            let y = s.bloc_output(b);
            let g = ((y / baseline[b].max(Fx(1)) - Fx::ONE) * hundred).clamp(-hundred, hundred);
            let growth =
                g * (Fx::ratio(8, 10) + Fx::ratio(1, 10) * Fx::int(bloc.charter.risk as i64));
            // Measured from the start, so a bloc whose land was uneven to begin with (which a
            // map of many small regions makes common) isn't marked down for it.
            let spread = wellbeing_spread(s, b) - bloc.wb_spread0;
            let wellbeing = weighted_wellbeing(s, b) - bloc.wellbeing0 - spread / Fx::int(10);
            let resilience = if bloc.losses_undefended.is_pos() {
                (bloc.losses_undefended - bloc.losses_taken) / bloc.losses_undefended * hundred
            } else {
                Fx::int(50)
            };
            let (k, n) = pledges_kept(s, b);
            let pledges = if n == 0 {
                Fx::int(50)
            } else {
                Fx::int(k as i64) * hundred / Fx::int(n as i64)
            };
            let score = Fx::ratio(40, 100) * growth
                + Fx::ratio(25, 100) * wellbeing
                + Fx::ratio(20, 100) * resilience
                + Fx::ratio(15, 100) * pledges;
            let victory = outcome.filter(|o| o.winner as usize == b).map(|o| o.path);
            Standing {
                bloc: b as u8,
                place: 0,
                score,
                growth,
                wellbeing,
                resilience,
                pledges,
                victory,
            }
        })
        .collect();
    // Winner first, then living blocs by score, then eliminated blocs; ties by seat.
    out.sort_by_key(|st| {
        let alive = s.blocs[st.bloc as usize].alive;
        (
            st.victory.is_none(),
            !alive,
            std::cmp::Reverse(st.score),
            st.bloc,
        )
    });
    for (i, st) in out.iter_mut().enumerate() {
        st.place = i as u8 + 1;
    }
    out
}
