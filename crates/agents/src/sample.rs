//! A small fixed moment context on the US Gulf coast, for tests, demos and
//! other workstreams building against this crate before the engine lands.

use mandate_types::{SeatId, TerritoryId};

use crate::moment::{IncomingOffer, MomentContext, ValidOffer};

fn s(x: &str) -> SeatId {
    SeatId::new(x)
}

/// Moment `m3` for seat `red`, with rivals `blue`, `green` and `gold`, no wars,
/// and one corridor pact offered by `blue`.
pub fn gulf_context() -> MomentContext {
    let regions = [
        ("us-tx-houston", Some("red")),
        ("us-tx-austin", Some("green")),
        ("us-la-batonrouge", Some("blue")),
        ("us-la-lafayette", Some("blue")),
        ("us-ga-atlanta", Some("gold")),
        ("us-ms-jackson", None),
    ];
    MomentContext {
        moment_id: "m3".into(),
        me: s("red"),
        rivals: ["blue", "green", "gold"].into_iter().map(s).collect(),
        at_war_with: Default::default(),
        regions: regions
            .into_iter()
            .map(|(r, h)| (TerritoryId::new(r), h.map(s)))
            .collect(),
        sectors: ["energy", "know", "make", "trade"].map(String::from).into(),
        hazards: ["storm", "flood", "heat"].map(String::from).into(),
        project_types: ["link", "hub", "levee"].map(String::from).into(),
        offers_to_me: vec![IncomingOffer {
            id: "m3-blue-1".into(),
            from: s("blue"),
            terms: ValidOffer::CorridorPact {
                a: TerritoryId::new("us-la-lafayette"),
                b: TerritoryId::new("us-tx-houston"),
                split_permille: 600,
            },
        }],
    }
}
