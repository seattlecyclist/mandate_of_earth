//! What happened in a season, for spectators, replays and the digest agents read.

use crate::fixed::Fx;
use mandate_types::{Hazard, HubKind, Sector};

/// One thing that happened. Region and bloc fields are indices into the map and seats.
#[allow(missing_docs)] // fields are self-describing: bloc, region, amount
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SeasonEvent {
    /// Capital invested in a sector.
    Invest {
        bloc: u8,
        region: u16,
        sector: Sector,
        amount: Fx,
    },
    /// A corridor was built.
    Link { bloc: u8, a: u16, b: u16, cost: Fx },
    /// Resilience raised.
    Fortify {
        bloc: u8,
        region: u16,
        hazard: Hazard,
        level: Fx,
    },
    /// A hub was founded.
    Found { bloc: u8, region: u16, hub: HubKind },
    /// Wellbeing spending.
    Care { bloc: u8, region: u16 },
    /// A national fund grant.
    Grant { bloc: u8, amount: Fx },
    /// Forces raised.
    Raise { bloc: u8, region: u16, forces: Fx },
    /// Forces moved one step.
    March {
        bloc: u8,
        from: u16,
        to: u16,
        forces: Fx,
    },
    /// Garrison raised.
    Garrison { bloc: u8, region: u16, level: u8 },
    /// An attack, won or lost.
    Assault {
        bloc: u8,
        from: u16,
        region: u16,
        attack: Fx,
        defence: Fx,
        won: bool,
    },
    /// War declared.
    WarDeclared { bloc: u8, target: u8 },
    /// An offer was made at a moment.
    OfferMade {
        id: u32,
        from: u8,
        to: u8,
        offer: crate::diplomacy::Offer,
    },
    /// An offer was answered; `applied` is false if accepted terms could no longer be met.
    OfferAnswered {
        id: u32,
        accepted: bool,
        applied: bool,
    },
    /// A bloc left a pact early.
    PactBroken { bloc: u8, pact: u32 },
    /// Treasury moved between blocs (aid or tribute).
    Payment { from: u8, to: u8, amount: Fx },
    /// A bloc started or lifted an embargo.
    Embargo { bloc: u8, target: u8, on: bool },
    /// A bloc spent influence lobbying another bloc's Assembly vote.
    Lobbied { bloc: u8, voter: u8 },
    /// A region changed hands by treaty.
    Ceded { region: u16, from: u8, to: u8 },
    /// A hazard hit.
    Shock {
        region: u16,
        hazard: Hazard,
        loss: Fx,
        avoided: Fx,
    },
}
