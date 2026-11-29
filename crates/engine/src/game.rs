//! The match API used by the match server, CLI and WASM build, plus the replay log.

use crate::blocs;
use crate::diplomacy::{self, Offer, OfferInput, Pending};
use crate::events::SeasonEvent;
use crate::fixed::Fx;
use crate::map::Map;
use crate::moments::{self, Due};
use crate::policy::{Policy, PolicyInput};
use crate::score::{self, Charter, Standing};
use crate::season;
use crate::state::State;
use crate::tuning::Tuning;
use crate::victory::{self, Outcome};
use mandate_types::{Error, Result};
use std::sync::Arc;

/// Log format version; bump when rules change in a way that alters old replays.
pub const LOG_VERSION: u32 = 1;

/// A validated input a seat gives at a moment. The log stores these, never raw model text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MomentInput {
    /// Replace the bloc's policy.
    Policy {
        /// The validated policy.
        policy: Policy,
    },
    /// Declare war on another bloc (only at moments). Both sides are then at war.
    DeclareWar {
        /// Target bloc.
        target: u8,
    },
    /// Make a validated offer to another bloc; it waits for an answer until the next season runs.
    Offer {
        /// Recipient.
        to: u8,
        /// Terms.
        offer: Offer,
    },
    /// Answer an offer addressed to this bloc.
    Answer {
        /// Offer id.
        offer: u32,
        /// Accept or decline.
        accept: bool,
    },
    /// Start (`on`) or lift an embargo on another bloc: trade income between them stops.
    Embargo {
        /// Target bloc.
        target: u8,
        /// Start or lift.
        on: bool,
    },
    /// Spend banked Assembly influence lobbying another bloc's vote, before the vote.
    Lobby {
        /// The voter to lobby.
        voter: u8,
        /// Influence to spend (capped at what the bloc holds).
        spend: Fx,
    },
    /// Leave a pact early (counts as broken).
    LeavePact {
        /// Pact id.
        pact: u32,
    },
    /// Set the bloc's charter (before the first season only).
    Charter {
        /// Pledges and risk dial.
        charter: Charter,
    },
}

/// One logged input, applied before season `season + 1` runs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoggedInput {
    /// Seasons completed when it was applied.
    pub season: u32,
    /// Bloc index.
    pub bloc: u8,
    /// The input.
    pub input: MomentInput,
}

/// Everything needed to replay and verify a match. No model is re-run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchLog {
    /// [`LOG_VERSION`] at record time.
    pub version: u32,
    /// Map id.
    pub map_id: String,
    /// Hash of the quantized map.
    #[serde(with = "hex64")]
    pub map_hash: u64,
    /// Hash of the tuning constants.
    #[serde(with = "hex64")]
    pub tuning_hash: u64,
    /// Match seed.
    pub seed: u64,
    /// Number of blocs.
    pub blocs: u8,
    /// Every moment input, in order.
    pub inputs: Vec<LoggedInput>,
    /// State hash after each season.
    #[serde(with = "hex64::vec")]
    pub hashes: Vec<u64>,
}

/// A running match.
#[derive(Debug, Clone)]
pub struct Match {
    map: Arc<Map>,
    tuning: Arc<Tuning>,
    seed: u64,
    state: State,
    log: MatchLog,
    /// Placings after the last season, for spotting a bloc being overtaken.
    ranks: Vec<usize>,
    /// Each bloc's output per season in the do-nothing run on the same seed (index = seasons completed).
    baseline: Arc<Vec<Vec<Fx>>>,
}

impl Match {
    /// Start a match: cut the map into `blocs` seats (2 to 8) by the seed, or play on
    /// one of the map's vetted cuts for that many blocs.
    pub fn new(map: Arc<Map>, tuning: Arc<Tuning>, seed: u64, blocs: usize) -> Result<Match> {
        if !(2..=8).contains(&blocs) || blocs > map.len() {
            return Err(Error::Invalid(format!("bad bloc count {blocs}")));
        }
        // A map's vetted cuts for this many blocs, if it has any (picked by seed);
        // otherwise cut the map here.
        let cuts: Vec<&Vec<u8>> = map
            .cuts
            .iter()
            .filter(|c| c.iter().max().map_or(0, |&m| m as usize + 1) == blocs)
            .collect();
        let owners = match cuts.len() {
            0 => blocs::partition(&map, seed, blocs),
            k => {
                let mut rng = crate::rng::Rng::stream(seed, 0, crate::rng::Stream::Setup);
                cuts[rng.below(k as u64) as usize].clone()
            }
        };
        // The log names the shared tuning; the match plays on it with this map's
        // per-country balance applied.
        let tuning_hash = tuning.hash();
        let tuning = Arc::new(tuning.for_map(&map));
        let mut state = State::new(&map, &owners, blocs);
        crate::victory::init(&map, &tuning, &mut state);
        // The do-nothing baseline every bloc's growth is measured against.
        let mut idle = state.clone();
        for b in &mut idle.blocs {
            b.policy = Policy::idle();
        }
        let mut baseline = vec![(0..blocs).map(|b| idle.bloc_output(b)).collect::<Vec<_>>()];
        for _ in 0..tuning.seasons {
            season::step(&map, &tuning, seed, &mut idle);
            baseline.push((0..blocs).map(|b| idle.bloc_output(b)).collect());
        }
        moments::plan(&mut state, &[], &[], &[]);
        let log = MatchLog {
            version: LOG_VERSION,
            map_id: map.id.clone(),
            map_hash: map.hash,
            tuning_hash,
            seed,
            blocs: blocs as u8,
            inputs: Vec::new(),
            hashes: Vec::new(),
        };
        let mut m = Match {
            map,
            tuning,
            seed,
            state,
            log,
            ranks: vec![0; blocs],
            baseline: Arc::new(baseline),
        };
        m.ranks = vec![0; blocs];
        for st in m.standings() {
            m.ranks[st.bloc as usize] = st.place as usize;
        }
        Ok(m)
    }

    /// Current state.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// A name for a bloc that fits the country: its home capital region's name, such
    /// as "California" or "São Paulo". Fixed for the match, even if the capital falls.
    pub fn bloc_name(&self, b: usize) -> &str {
        let home = self.state.blocs[b].home_capital as usize;
        &self.map.regions[home].name
    }

    /// The map.
    pub fn map(&self) -> &Map {
        &self.map
    }

    /// The log so far.
    pub fn log(&self) -> &MatchLog {
        &self.log
    }

    /// True once every season has run.
    pub fn is_over(&self) -> bool {
        self.state.season >= self.tuning.seasons || self.state.outcome.is_some()
    }

    /// The early victory that ended the match, if any.
    pub fn outcome(&self) -> Option<Outcome> {
        self.state.outcome
    }

    /// Moments to hold before the next season: which blocs, and why.
    pub fn moments_due(&self) -> &[(u8, Due)] {
        &self.state.due
    }

    /// Current placings and score breakdown.
    pub fn standings(&self) -> Vec<Standing> {
        let season = (self.state.season as usize).min(self.baseline.len() - 1);
        score::standings(&self.state, &self.baseline[season], self.state.outcome)
    }

    /// Progress toward each victory path for a bloc, 0 to 1.
    pub fn progress(&self, bloc: usize) -> [Fx; 5] {
        victory::progress(&self.tuning, &self.state, bloc)
    }

    /// What stands between a bloc and each victory path.
    pub fn diagnose(&self, bloc: usize) -> [victory::Diagnosis; 5] {
        victory::diagnose(&self.tuning, &self.state, bloc)
    }

    /// Set a bloc's charter (pledges and risk). Only before the first season.
    pub fn set_charter(&mut self, bloc: usize, charter: Charter) -> Result<()> {
        if self.state.season > 0 {
            return Err(Error::Invalid(
                "charters are set before the first season".into(),
            ));
        }
        self.apply(
            bloc,
            MomentInput::Charter {
                charter: charter.validated(),
            },
        )
        .map(|_| ())
    }

    /// Apply a validated input for a bloc, log it, and return what it caused.
    pub fn apply(&mut self, bloc: usize, input: MomentInput) -> Result<Vec<SeasonEvent>> {
        if bloc >= self.state.blocs.len() {
            return Err(Error::Invalid(format!("no bloc {bloc}")));
        }
        if self.is_over() {
            return Err(Error::Invalid("match is over".into()));
        }
        let ev = apply_input(&self.map, &self.tuning, &mut self.state, bloc, &input);
        self.log.inputs.push(LoggedInput {
            season: self.state.season,
            bloc: bloc as u8,
            input,
        });
        Ok(ev)
    }

    /// Validate an untrusted policy from a model and apply it.
    pub fn set_policy(&mut self, bloc: usize, input: &PolicyInput) -> Result<()> {
        let policy = Policy::from_input(input, &self.map);
        self.apply(bloc, MomentInput::Policy { policy }).map(|_| ())
    }

    /// Validate an untrusted offer and make it. Returns the offer id, or an error if its terms are invalid now.
    pub fn offer(&mut self, from: usize, to: usize, input: &OfferInput) -> Result<u32> {
        if from >= self.state.blocs.len() {
            return Err(Error::Invalid(format!("no bloc {from}")));
        }
        let offer =
            diplomacy::validate(&self.map, &self.state, from, to, input).ok_or_else(|| {
                Error::Invalid("offer names unknown regions or terms not allowed now".into())
            })?;
        let id = self.state.next_id;
        self.apply(
            from,
            MomentInput::Offer {
                to: to as u8,
                offer,
            },
        )?;
        Ok(id)
    }

    /// Run the next season. Returns its events, or an error once the match is over.
    pub fn step(&mut self) -> Result<Vec<SeasonEvent>> {
        if self.is_over() {
            return Err(Error::Invalid("match is over".into()));
        }
        let ranks = |m: &Match| -> Vec<usize> {
            let mut r = vec![0; m.state.blocs.len()];
            for st in m.standings() {
                r[st.bloc as usize] = st.place as usize;
            }
            r
        };
        let before = std::mem::take(&mut self.ranks);
        let ev = season::step(&self.map, &self.tuning, self.seed, &mut self.state);
        let shock: Vec<Fx> = (0..self.state.blocs.len())
            .map(|b| {
                let loss: Fx = self
                    .state
                    .regions
                    .iter()
                    .filter(|r| r.owner as usize == b)
                    .map(|r| r.loss)
                    .sum();
                loss / self.state.bloc_output(b).max(Fx(1))
            })
            .collect();
        let after = ranks(self);
        if self.is_over() {
            self.state.due.clear();
        } else {
            moments::capitals(&self.map, &mut self.state);
            moments::threats(&self.tuning, &mut self.state);
            moments::plan(&mut self.state, &shock, &after, &before);
        }
        self.ranks = after;
        self.log.hashes.push(self.state.hash());
        Ok(ev)
    }

    /// Run every remaining season with the current policies.
    pub fn run_to_end(&mut self) {
        while self.step().is_ok() {}
    }
}

fn apply_input(
    map: &Map,
    t: &Tuning,
    s: &mut State,
    bloc: usize,
    input: &MomentInput,
) -> Vec<SeasonEvent> {
    let mut ev = Vec::new();
    match input {
        MomentInput::Policy { policy } => s.blocs[bloc].policy = policy.clone(),
        MomentInput::DeclareWar { target } => {
            let x = *target as usize;
            if x < s.blocs.len() && x != bloc && s.blocs[x].alive && !s.at_war(bloc, x) {
                let joined = diplomacy::declare(s, bloc, x);
                s.blocs[bloc].declared_war = true;
                s.blocs[bloc].owed_moment = true;
                s.blocs[x].owed_moment = true;
                ev.push(SeasonEvent::WarDeclared {
                    bloc: bloc as u8,
                    target: *target,
                });
                diplomacy::defenders_join(s, bloc, &joined, &mut ev);
            }
        }
        MomentInput::Lobby { voter, spend } => {
            let n = s.blocs.len();
            let v = *voter as usize;
            let spend = (*spend).clamp(Fx::ZERO, s.blocs[bloc].influence);
            if v < n
                && v != bloc
                && s.blocs[v].alive
                && spend.is_pos()
                && s.season < t.assembly_season
            {
                s.blocs[bloc].influence -= spend;
                s.sway[v * n + bloc] += spend;
                ev.push(SeasonEvent::Lobbied {
                    bloc: bloc as u8,
                    voter: *voter,
                });
            }
        }
        MomentInput::Embargo { target, on } => {
            if diplomacy::set_embargo(s, bloc, *target as usize, *on) {
                ev.push(SeasonEvent::Embargo {
                    bloc: bloc as u8,
                    target: *target,
                    on: *on,
                });
            }
        }
        MomentInput::Offer { to, offer } => {
            if (*to as usize) < s.blocs.len() && *to as usize != bloc && s.pending.len() < 64 {
                let id = s.next_id;
                s.next_id += 1;
                if matches!(
                    offer,
                    Offer::Peace { .. } | Offer::Ceasefire { .. } | Offer::PeaceTreaty { .. }
                ) {
                    s.blocs[bloc].owed_moment = true;
                    s.blocs[*to as usize].owed_moment = true;
                }
                s.pending.push(Pending {
                    id,
                    from: bloc as u8,
                    to: *to,
                    offer: offer.clone(),
                });
                ev.push(SeasonEvent::OfferMade {
                    id,
                    from: bloc as u8,
                    to: *to,
                    offer: offer.clone(),
                });
            }
        }
        MomentInput::Answer { offer, accept } => {
            if let Some(i) = s
                .pending
                .iter()
                .position(|p| p.id == *offer && p.to as usize == bloc)
            {
                let p = s.pending.remove(i);
                let applied = *accept && diplomacy::accept(map, t, s, &p, &mut ev);
                ev.push(SeasonEvent::OfferAnswered {
                    id: p.id,
                    accepted: *accept,
                    applied,
                });
            }
        }
        MomentInput::Charter { charter } => {
            if s.season == 0 {
                s.blocs[bloc].charter = charter.clone().validated();
            }
        }
        MomentInput::LeavePact { pact } => {
            if diplomacy::leave(s, bloc, *pact) {
                ev.push(SeasonEvent::PactBroken {
                    bloc: bloc as u8,
                    pact: *pact,
                });
            }
        }
    }
    ev
}

/// Replay a log against the map and tuning, checking the hash after every
/// season. Returns the final state, or the first season that diverged.
pub fn replay(map: Arc<Map>, tuning: Arc<Tuning>, log: &MatchLog) -> Result<State> {
    replay_each(map, tuning, log, |_, _| {})
}

/// [`replay`], calling `each(season, state)` after every season's hash checks
/// out (seasons count from 1), so a viewer can draw the match season by season.
pub fn replay_each(
    map: Arc<Map>,
    tuning: Arc<Tuning>,
    log: &MatchLog,
    mut each: impl FnMut(u32, &State),
) -> Result<State> {
    if log.version != LOG_VERSION {
        return Err(Error::Invalid(format!(
            "log version {} != {LOG_VERSION}",
            log.version
        )));
    }
    if log.map_hash != map.hash || log.tuning_hash != tuning.hash() {
        return Err(Error::Invalid("map or tuning differs from the log".into()));
    }
    let mut m = Match::new(map, tuning, log.seed, log.blocs as usize)?;
    let mut next = 0;
    for (i, &want) in log.hashes.iter().enumerate() {
        while let Some(li) = log.inputs.get(next).filter(|li| li.season as usize == i) {
            m.apply(li.bloc as usize, li.input.clone())?;
            next += 1;
        }
        m.step()?;
        let got = m.state.hash();
        if got != want {
            return Err(Error::Invalid(format!(
                "season {} diverged: {got:016x} != {want:016x}",
                i + 1
            )));
        }
        each(i as u32 + 1, &m.state);
    }
    if next != log.inputs.len() {
        return Err(Error::Invalid(
            "log has inputs after its last season".into(),
        ));
    }
    Ok(m.state)
}

/// Hashes serialize as 16-digit hex strings, so JavaScript clients read them exactly.
mod hex64 {
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{v:016x}"))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let s = String::deserialize(d)?;
        u64::from_str_radix(&s, 16).map_err(D::Error::custom)
    }
    pub mod vec {
        use super::*;
        pub fn serialize<S: Serializer>(v: &[u64], s: S) -> Result<S::Ok, S::Error> {
            s.collect_seq(v.iter().map(|h| format!("{h:016x}")))
        }
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
            Vec::<String>::deserialize(d)?
                .iter()
                .map(|s| u64::from_str_radix(s, 16).map_err(D::Error::custom))
                .collect()
        }
    }
}
