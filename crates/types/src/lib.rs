//! Shared contracts for Mandate of Earth.
//!
//! Every type that crosses a crate boundary lives here, together with a mock
//! of each service trait (see [`mocks`]). Changes are additive and small, so
//! parallel workstreams can rebase onto them easily.

pub mod error;
pub mod feedback;
pub mod ids;
pub mod lobby;
pub mod map;
pub mod match_state;
pub mod mocks;
pub mod name;
pub mod services;
pub mod summary;
pub mod world;

pub use error::{Error, Result};
pub use feedback::{
    FeedbackConsent, FeedbackContext, FeedbackKind, FeedbackReceipt, FeedbackReport,
    FeedbackStatus, FeedbackUpdate,
};
pub use ids::{FeedbackId, MatchId, PlayerId, SeatId, TerritoryId};
pub use lobby::{
    LiveMatch, PrivateRoom, RecentMatch, RoomKind, RoomState, RoomView, SeatFill, SeatInfo,
};
pub use map::{
    CutData, Hazard, HubKind, LinkData, MapBalance, MapData, RegionData, Sector, HAZARDS, SECTORS,
};
pub use match_state::{
    Command, Commander, Draft, DraftCard, DraftOption, DraftSummary, Event, Happening, JoinRequest,
    MatchState, Moment, MomentKind, MomentView, Offer, PublicBloc, RoomInfo, Season, SeasonOwners,
    SeatKind, Ticket, MAX_BRIEF, MAX_LABEL, MAX_OPTIONS, MAX_ORDER, MAX_PITCH,
};

pub use world::{
    is_house, tally, CivLook, CountryShares, CountryTally, Dominance, Era, MatchInfluence, Share,
    World, WorldCountry, HOUSE_CIVS,
};

/// Wire protocol version shared by engine, servers and clients.
pub const PROTOCOL_VERSION: &str = "0.1";
