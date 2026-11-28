//! The fuzz targets. Each is a plain function so stable tests and cargo-fuzz share it.

use arbitrary::Unstructured;
use mandate_types::{Event, MatchState, Moment, Offer};
use serde::{de::DeserializeOwned, Serialize};

use crate::{gen, MAX_INPUT};

/// Parse untrusted JSON as `T`. Whatever parses must re-encode and parse back
/// to the same value, so no input can mean two different things to two services.
fn json_roundtrip<T>(data: &[u8])
where
    T: DeserializeOwned + Serialize + PartialEq + std::fmt::Debug,
{
    if data.len() > MAX_INPUT {
        return;
    }
    let Ok(v) = serde_json::from_slice::<T>(data) else {
        return;
    };
    let again = serde_json::to_vec(&v).expect("a parsed value must serialize");
    let back: T = serde_json::from_slice(&again).expect("re-encoded JSON must parse");
    assert_eq!(v, back, "JSON round trip changed the value");
}

/// A moment answer request as an agent or gateway would send it.
pub fn moment_json(data: &[u8]) {
    json_roundtrip::<Moment>(data);
}

/// A diplomatic offer, whose terms are free text from another player.
pub fn offer_json(data: &[u8]) {
    json_roundtrip::<Offer>(data);
}

/// An event, as replayed from logs and pushed to MCP subscribers.
pub fn event_json(data: &[u8]) {
    json_roundtrip::<Event>(data);
}

/// A full match snapshot, as loaded from storage or a replay file.
pub fn match_state_json(data: &[u8]) {
    json_roundtrip::<MatchState>(data);
}

/// Well-formed values built from the bytes must survive a JSON round trip.
pub fn structured_roundtrip(data: &[u8]) {
    fn check<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(v: T) {
        let j = serde_json::to_vec(&v).expect("serialize");
        let back: T = serde_json::from_slice(&j).expect("own output must parse");
        assert_eq!(v, back);
    }
    let mut u = Unstructured::new(data);
    match u.int_in_range(0..=3u8) {
        Ok(0) => {
            if let Ok(v) = gen::moment(&mut u) {
                check(v)
            }
        }
        Ok(1) => {
            if let Ok(v) = gen::offer(&mut u) {
                check(v)
            }
        }
        Ok(2) => {
            if let Ok(v) = gen::event(&mut u) {
                check(v)
            }
        }
        Ok(_) => {
            if let Ok(v) = gen::match_state(&mut u) {
                check(v)
            }
        }
        Err(_) => {}
    }
}
