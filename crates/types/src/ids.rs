//! Opaque identifiers.

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        pub struct $name(pub String);
        impl $name {
            /// Wrap a string as an id.
            pub fn new(s: impl Into<String>) -> Self { Self(s.into()) }
        }
    };
}

id!(/// A match (one game on one map).
    MatchId);
id!(/// A human player account.
    PlayerId);
id!(/// A seat in a match: a player's agent or a house agent.
    SeatId);
id!(/// A real-world territory on the map, such as an ISO country or a US state.
    TerritoryId);
id!(/// A feedback report saved by the feedback store.
    FeedbackId);
