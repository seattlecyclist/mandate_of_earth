//! Invite links: a signed link that seats a friend where a house agent would sit.
//!
//! The link carries the room, the inviter and an expiry, signed with a server
//! key so it cannot be forged or altered. Redeeming seats the friend in that room,
//! or in the inviter's next room when the first is full.

use crate::clock::Clock;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use mandate_types::{Error, PlayerId, Result, SeatId};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::sync::Arc;

/// Invites live a week.
pub const INVITE_TTL_SECS: u64 = 7 * 24 * 3600;

/// What a link says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    /// Room the friend is invited to.
    pub room: String,
    /// Player who invited them.
    pub inviter: PlayerId,
    /// Unix seconds after which the link is void.
    pub expires_at: u64,
}

/// Seats guests; implemented by `match-server`.
pub trait SeatAllocator: Send + Sync {
    /// Seat `guest` in `room` where a house agent would sit. `None` if the room is full or started.
    fn seat_guest(&self, room: &str, guest: &PlayerId) -> Result<Option<SeatId>>;
    /// The inviter's next open room, if any.
    fn next_room(&self, inviter: &PlayerId) -> Result<Option<String>>;
}

/// Signs and checks invite codes.
pub struct Invites {
    key: Vec<u8>,
    base: String,
    clock: Arc<dyn Clock>,
}

impl Invites {
    /// `key` is the server's signing key (from the key service, never from source);
    /// `base` is the public origin, such as `https://mandateofearth.com`.
    pub fn new(key: &[u8], base: &str, clock: Arc<dyn Clock>) -> Result<Self> {
        if key.len() < 32 {
            return Err(Error::Invalid(
                "invite key must be at least 32 bytes".into(),
            ));
        }
        Ok(Self {
            key: key.to_vec(),
            base: base.trim_end_matches('/').to_string(),
            clock,
        })
    }

    fn mac(&self, payload: &[u8]) -> Hmac<Sha256> {
        // new_from_slice accepts any key length.
        let mut m = Hmac::<Sha256>::new_from_slice(&self.key).expect("hmac key");
        m.update(b"moe-invite-v1");
        m.update(payload);
        m
    }

    /// Create the invite link for `room`.
    pub fn link(&self, room: &str, inviter: &PlayerId) -> Result<String> {
        let inv = Invite {
            room: room.into(),
            inviter: inviter.clone(),
            expires_at: self.clock.now() + INVITE_TTL_SECS,
        };
        let payload =
            serde_json::to_vec(&inv).map_err(|e| Error::Internal(format!("invite: {e}")))?;
        let sig = self.mac(&payload).finalize().into_bytes();
        Ok(format!(
            "{}/i/{}.{}",
            self.base,
            URL_SAFE_NO_PAD.encode(&payload),
            URL_SAFE_NO_PAD.encode(sig)
        ))
    }

    /// Check a link or bare code and return what it says.
    pub fn verify(&self, link_or_code: &str) -> Result<Invite> {
        let bad = || Error::Invalid("invalid invite".into());
        let code = link_or_code.rsplit('/').next().ok_or_else(bad)?;
        let (p, s) = code.split_once('.').ok_or_else(bad)?;
        let payload = URL_SAFE_NO_PAD.decode(p).map_err(|_| bad())?;
        let sig = URL_SAFE_NO_PAD.decode(s).map_err(|_| bad())?;
        self.mac(&payload).verify_slice(&sig).map_err(|_| bad())?;
        let inv: Invite = serde_json::from_slice(&payload).map_err(|_| bad())?;
        if inv.expires_at <= self.clock.now() {
            return Err(Error::Invalid("invite expired".into()));
        }
        Ok(inv)
    }

    /// Seat the friend from a verified invite: the invited room, else the inviter's next room.
    pub fn redeem(
        &self,
        link_or_code: &str,
        guest: &PlayerId,
        seats: &dyn SeatAllocator,
    ) -> Result<(String, SeatId)> {
        let inv = self.verify(link_or_code)?;
        if inv.inviter == *guest {
            return Err(Error::Invalid("you cannot redeem your own invite".into()));
        }
        if let Some(seat) = seats.seat_guest(&inv.room, guest)? {
            return Ok((inv.room, seat));
        }
        if let Some(next) = seats.next_room(&inv.inviter)? {
            if let Some(seat) = seats.seat_guest(&next, guest)? {
                return Ok((next, seat));
            }
        }
        Err(Error::Limit("no open seat for this invite".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;

    const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";

    /// Room "r1" is full; "r2" has a seat.
    struct Rooms;
    impl SeatAllocator for Rooms {
        fn seat_guest(&self, room: &str, _: &PlayerId) -> Result<Option<SeatId>> {
            Ok((room == "r2").then(|| SeatId::new("s3")))
        }
        fn next_room(&self, _: &PlayerId) -> Result<Option<String>> {
            Ok(Some("r2".into()))
        }
    }

    #[test]
    fn roundtrip_and_tamper() {
        let c = Arc::new(ManualClock::new(100));
        let i = Invites::new(KEY, "https://moe.invalid/", c.clone()).unwrap();
        let l = i.link("r1", &PlayerId::new("a")).unwrap();
        assert!(l.starts_with("https://moe.invalid/i/"));
        assert_eq!(i.verify(&l).unwrap().room, "r1");
        let other = Invites::new(&[7u8; 32], "https://moe.invalid", c.clone()).unwrap();
        assert!(other.verify(&l).is_err());
        let forged = l.replacen("i/", "i/x", 1);
        assert!(i.verify(&forged).is_err());
        assert!(i.verify("garbage").is_err());
    }

    #[test]
    fn expires_and_short_key_refused() {
        let c = Arc::new(ManualClock::new(0));
        let i = Invites::new(KEY, "https://moe.invalid", c.clone()).unwrap();
        let l = i.link("r1", &PlayerId::new("a")).unwrap();
        c.advance(INVITE_TTL_SECS);
        assert!(i.verify(&l).is_err());
        assert!(Invites::new(b"short", "https://moe.invalid", c.clone()).is_err());
    }

    #[test]
    fn full_room_falls_back_to_next_room_and_self_redeem_refused() {
        let c = Arc::new(ManualClock::new(0));
        let i = Invites::new(KEY, "https://moe.invalid", c.clone()).unwrap();
        let l = i.link("r1", &PlayerId::new("a")).unwrap();
        let (room, seat) = i.redeem(&l, &PlayerId::new("friend"), &Rooms).unwrap();
        assert_eq!((room.as_str(), seat.0.as_str()), ("r2", "s3"));
        assert!(i.redeem(&l, &PlayerId::new("a"), &Rooms).is_err());
    }
}
