//! The match API used by the match server, CLI and WASM build, plus the replay log.

use crate::blocs;
use crate::diplomacy::{self, Offer, OfferInput, Pending};
use crate::events::SeasonEvent;
use crate::map::Map;
use crate::policy::{Policy, PolicyInput};
use crate::season;
use crate::state::State;
use crate::tuning::Tuning;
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
    /// Leave a pact early (counts as broken).
    LeavePact {
        /// Pact id.
        pact: u32,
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
}

impl Match {
    /// Start a match: cut the map into `blocs` seats (2 to 8) by the seed.
    pub fn new(map: Arc<Map>, tuning: Arc<Tuning>, seed: u64, blocs: usize) -> Result<Match> {
        if !(2..=8).contains(&blocs) || blocs > map.len() {
            return Err(Error::Invalid(format!("bad bloc count {blocs}")));
        }
        let owners = blocs::partition(&map, seed, blocs);
        let state = State::new(&map, &owners, blocs);
        let log = MatchLog {
            version: LOG_VERSION,
            map_id: map.id.clone(),
            map_hash: map.hash,
            tuning_hash: tuning.hash(),
            seed,
            blocs: blocs as u8,
            inputs: Vec::new(),
            hashes: Vec::new(),
        };
        Ok(Match {
            map,
            tuning,
            seed,
            state,
            log,
        })
    }

    /// Current state.
    pub fn state(&self) -> &State {
        &self.state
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
        self.state.season >= self.tuning.seasons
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
        let ev = season::step(&self.map, &self.tuning, self.seed, &mut self.state);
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
                diplomacy::declare(s, bloc, x);
                ev.push(SeasonEvent::WarDeclared {
                    bloc: bloc as u8,
                    target: *target,
                });
            }
        }
        MomentInput::Offer { to, offer } => {
            if (*to as usize) < s.blocs.len() && *to as usize != bloc && s.pending.len() < 64 {
                let id = s.next_id;
                s.next_id += 1;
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
