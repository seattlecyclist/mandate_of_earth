//! Builds shared-contract values from fuzz bytes, so targets can explore
//! well-formed values as well as malformed JSON. Kept here rather than as
//! `derive(Arbitrary)` in `crates/types` so the shared crate gains no dependency.

use arbitrary::{Result, Unstructured};
use mandate_types::{
    Event, MatchId, MatchState, Moment, MomentKind, Offer, Season, SeatId, SeatKind, TerritoryId,
};

fn text(u: &mut Unstructured<'_>) -> Result<String> {
    // Mix short ASCII ids with arbitrary Unicode, including control characters.
    if u.ratio(1, 2)? {
        let n = u.int_in_range(0..=12)?;
        (0..n)
            .map(|_| Ok(char::from(u.int_in_range(b' '..=b'~')?)))
            .collect()
    } else {
        u.arbitrary()
    }
}

fn season(u: &mut Unstructured<'_>) -> Result<Season> {
    Ok(Season(u.arbitrary()?))
}

fn seat(u: &mut Unstructured<'_>) -> Result<SeatId> {
    Ok(SeatId(text(u)?))
}

fn seat_kind(u: &mut Unstructured<'_>) -> Result<SeatKind> {
    Ok(*u.choose(&[SeatKind::PlayerMcp, SeatKind::House, SeatKind::Autopilot])?)
}

fn moment_kind(u: &mut Unstructured<'_>) -> Result<MomentKind> {
    Ok(*u.choose(&[
        MomentKind::Directive,
        MomentKind::Diplomacy,
        MomentKind::Campaign,
        MomentKind::Statement,
    ])?)
}

/// A moment with arbitrary fields.
pub fn moment(u: &mut Unstructured<'_>) -> Result<Moment> {
    Ok(Moment {
        match_id: MatchId(text(u)?),
        seat: seat(u)?,
        season: season(u)?,
        kind: moment_kind(u)?,
        deadline_secs: u.arbitrary()?,
    })
}

/// An offer with arbitrary (untrusted) terms.
pub fn offer(u: &mut Unstructured<'_>) -> Result<Offer> {
    Ok(Offer {
        from: seat(u)?,
        to: seat(u)?,
        terms: text(u)?,
    })
}

/// Any event variant.
pub fn event(u: &mut Unstructured<'_>) -> Result<Event> {
    let m = MatchId(text(u)?);
    Ok(match u.int_in_range(0..=3)? {
        0 => Event::SeasonStarted(m, season(u)?),
        1 => Event::MomentOpened(moment(u)?),
        2 => Event::TerritoryChanged(
            m,
            TerritoryId(text(u)?),
            if u.arbitrary()? { Some(seat(u)?) } else { None },
        ),
        _ => Event::MatchEnded(m),
    })
}

/// A match snapshot with up to 8 seats and 64 territories.
pub fn match_state(u: &mut Unstructured<'_>) -> Result<MatchState> {
    let seats = (0..u.int_in_range(0..=8)?)
        .map(|_| {
            let civ = if u.arbitrary()? { Some(text(u)?) } else { None };
            Ok((seat(u)?, seat_kind(u)?, civ))
        })
        .collect::<Result<_>>()?;
    let owners = (0..u.int_in_range(0..=64)?)
        .map(|_| {
            let t = TerritoryId(text(u)?);
            Ok((t, if u.arbitrary()? { Some(seat(u)?) } else { None }))
        })
        .collect::<Result<_>>()?;
    Ok(MatchState {
        id: MatchId(text(u)?),
        country: String::new(),
        season: season(u)?,
        seats,
        owners,
        seasons: u.arbitrary()?,
        ended: u.arbitrary()?,
        winner: if u.arbitrary()? { Some(seat(u)?) } else { None },
        path: if u.arbitrary()? { Some(text(u)?) } else { None },
        blocs: vec![],
    })
}
