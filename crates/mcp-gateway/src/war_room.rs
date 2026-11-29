//! The War Room: `open_war_room`, the tool Claude lists as a global entry
//! point (its Artifacts page and sidebar pin). It opens the world view with
//! no request from the player, so every input is optional and `{}` gets a
//! useful start: the world map this era (what `get_world` returns), the
//! player's standing on it, and the next rooms to join.

use mandate_types::{RoomInfo, World};
use serde_json::{json, Value};

/// The tool's name: no double underscores or dots, or Claude can't open it.
pub const TOOL: &str = "open_war_room";

/// Most rooms the War Room lists.
pub const MAX_ROOMS: usize = 6;

/// `open_war_room` arguments. Every one is optional.
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct WarRoomArgs {
    /// Optional country id from list_countries, such as `us`, to put that
    /// country's rooms first. Leave out for every country.
    #[serde(default)]
    pub country: Option<String>,
}

/// The War Room payload: `get_world`'s fields at the top level (so the world
/// view draws it as it is), plus `standing`, `rooms`, `war_room` and `next`.
pub fn war_room(
    world: &World,
    mut rooms: Vec<RoomInfo>,
    country: Option<&str>,
    signed_in: bool,
) -> Value {
    let mut v = serde_json::to_value(world).unwrap_or_else(|_| json!({}));
    let country = country
        .map(str::trim)
        .filter(|c| !c.is_empty() && c.len() <= 32)
        .map(str::to_ascii_lowercase);
    rooms.sort_by_key(|r| r.starts_at);
    if let Some(c) = &country {
        // A stable sort keeps the soonest first within each group.
        rooms.sort_by_key(|r| r.country != *c);
    }
    rooms.truncate(MAX_ROOMS);
    let standing = world.you.as_ref().map(|civ| {
        match world.dominance.iter().find(|d| &d.civ == civ) {
            Some(d) => json!({"civ": civ, "rank": d.rank, "score_permille": d.score_permille, "countries": d.countries}),
            None => json!({"civ": civ, "rank": null, "score_permille": 0, "countries": 0}),
        }
    });
    let next = match (signed_in, &standing, rooms.is_empty()) {
        (false, _, _) => "This is the War Room: the world map, the dominance board and the next rooms. Sign in to Mandate of Earth (connect the connector) to play.",
        (true, None, _) => "This is the War Room. Your player has no civilization yet: ask what to call it and call create_civilization, then help them write a charter (save_charter) and join a room.",
        (true, Some(_), false) => "This is the War Room. To play, help your player pick one of these rooms and call join_room (it uses the charter saved with save_charter).",
        (true, Some(_), true) => NO_ROOMS,
    };
    v["standing"] = standing.unwrap_or(Value::Null);
    v["rooms"] = json!(rooms);
    v["war_room"] = json!({"country": country, "signed_in": signed_in});
    v["next"] = json!(next);
    v
}

/// The War Room's next step when no public room is open.
pub const NO_ROOMS: &str = "This is the War Room. No public room is open right now: offer your player join_room with play_now to start a match against house agents at once, or create_private_room to play with friends.";
