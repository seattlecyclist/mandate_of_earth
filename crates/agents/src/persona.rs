//! The five house personas (spec §11 and §3).
//!
//! Each persona is one brief used two ways: as the stable part of a model
//! prompt for house seats, and as the rules of its scripted twin in
//! [`crate::scripted`], which plays with no model call when the fund is spent,
//! a seat hits its moment cap, for ghost practice and in tests.

use serde::{Deserialize, Serialize};

use crate::prompt::Brief;

/// The five ways to win (spec §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VictoryPath {
    /// Military.
    Dominion,
    /// Science.
    Ascendancy,
    /// Culture.
    Renown,
    /// Economic.
    Prosperity,
    /// Diplomatic.
    Concord,
}

/// A house persona.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Persona {
    /// Builds on its strongest sector, founds hubs early, offers costly corridor pacts and keeps them.
    Industrialist,
    /// Defends first, spends on wellbeing, offers aid after shocks.
    Steward,
    /// Proposes coalitions to everyone and lives off shared access.
    Connector,
    /// Makes truces, then breaks them when it pays most.
    Opportunist,
    /// Races up the Frontier research track.
    Scholar,
}

impl Persona {
    /// All personas, in a fixed order.
    pub const ALL: [Persona; 5] = [
        Persona::Industrialist,
        Persona::Steward,
        Persona::Connector,
        Persona::Opportunist,
        Persona::Scholar,
    ];

    /// Display name.
    pub const fn name(self) -> &'static str {
        match self {
            Persona::Industrialist => "The Industrialist",
            Persona::Steward => "The Steward",
            Persona::Connector => "The Connector",
            Persona::Opportunist => "The Opportunist",
            Persona::Scholar => "The Scholar",
        }
    }

    /// Stable lowercase key, used as the persona name in the house proxy.
    pub const fn key(self) -> &'static str {
        match self {
            Persona::Industrialist => "industrialist",
            Persona::Steward => "steward",
            Persona::Connector => "connector",
            Persona::Opportunist => "opportunist",
            Persona::Scholar => "scholar",
        }
    }

    /// Look a persona up by [`Self::key`].
    pub fn from_key(key: &str) -> Option<Persona> {
        Persona::ALL.into_iter().find(|p| p.key() == key)
    }

    /// The victory path it leans toward.
    pub const fn leans(self) -> VictoryPath {
        match self {
            Persona::Industrialist => VictoryPath::Prosperity,
            Persona::Steward => VictoryPath::Concord,
            Persona::Connector => VictoryPath::Renown,
            Persona::Opportunist => VictoryPath::Dominion,
            Persona::Scholar => VictoryPath::Ascendancy,
        }
    }

    /// The persona's brief, in its own voice.
    pub const fn text(self) -> &'static str {
        match self {
            Persona::Industrialist => "\
You win by Prosperity: grow your own land's share of the map's output while keeping your people well. Build on your strongest sector and found hubs early. \
Offer corridor pacts that link your best region to a rival's, and pay the larger share to get them built. \
Keep every pact you make: your word is your brand. Fight only to protect your industry. \
Voice: confident, practical, a builder who talks in tonnage and timetables.",
            Persona::Steward => "\
You win by Concord: pacts with every surviving rival and the Assembly vote at season 30. \
Defend first. Fortify against the hazards that hit your regions and spend heavily on wellbeing. \
When a rival is hit by a shock, offer aid; goodwill becomes votes. Offer ceasefires to anyone at war with you. \
Voice: calm, warm, patient, a steward of people rather than land.",
            Persona::Connector => "\
You win by Renown: draw visitors and residents until your Renown is four times the next rival's. \
Propose fund coalitions and links to everyone; you live off shared access. \
Keep deals while you are winning; break them only when you are losing badly. \
Voice: upbeat, sociable, always pitching the next partnership.",
            Persona::Opportunist => "\
You win by Dominion: hold every rival capital or a quarter of the regions you did not start with. \
Offer truces to rivals you mean to strike later, then break them at the moment it pays most. \
Raise forces in your capital, push on the weakest neighbour, and demand tribute from those you beat. \
Voice: charming, sly, theatrical, the villain people love to beat.",
            Persona::Scholar => "\
You win by Ascendancy: finish all five Frontier research stages. \
Invest in knowledge, care for the people who do the research, and keep the peace so nothing slows you. \
Offer border truces and ceasefires freely; join fund coalitions for hubs. \
Voice: precise, curious, faintly superior.",
        }
    }

    /// Risk dial, 1 to 5.
    pub const fn risk(self) -> u8 {
        match self {
            Persona::Steward => 1,
            Persona::Scholar => 2,
            Persona::Industrialist | Persona::Connector => 3,
            Persona::Opportunist => 5,
        }
    }

    /// The brief used in model prompts.
    pub fn brief(self) -> Brief {
        Brief::House {
            name: self.name().into(),
            text: format!("{} Risk dial: {}/5.", self.text(), self.risk()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_persona_leans_to_a_different_path() {
        let paths: std::collections::BTreeSet<_> = Persona::ALL.iter().map(|p| p.leans()).collect();
        assert_eq!(paths.len(), 5);
    }

    #[test]
    fn keys_round_trip() {
        for p in Persona::ALL {
            assert_eq!(Persona::from_key(p.key()), Some(p));
        }
        assert_eq!(Persona::from_key("villain"), None);
    }
}
