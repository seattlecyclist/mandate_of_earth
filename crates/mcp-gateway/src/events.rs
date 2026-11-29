//! Events (spec §17): the `io.modelcontextprotocol/events` extension plus
//! resource subscriptions, the first two rungs of the fallback ladder.
//!
//! - `events/list` declares the event types; `events/poll` returns a seat's
//!   events after a cursor and costs no model tokens when nothing changed.
//! - `subscriptions/listen` on `charter://matches/{id}/state` or
//!   `match://{id}/seat` sends `notifications/resources/updated` after each
//!   season and when a moment opens for the seat.
//!
//! - `events/stream` holds one request open and sends each of the seat's events
//!   as a `notifications/events/event` on it, ending when the match ends, the
//!   client cancels, or `STREAM_MAX` passes. Over Streamable HTTP this is the
//!   request's own SSE stream, so the client never needs a public endpoint.
//!
//! Match events are public (spectators see the same stream); only a
//! `match.moment` for the caller's own seat is passed on as that event type.

use mandate_types::{Event, MatchId, SeatId};
use serde_json::{json, Value};

/// Extension id advertised in the server capabilities.
pub const EXTENSION: &str = "io.modelcontextprotocol/events";
/// Most events returned by one poll.
pub const POLL_MAX: usize = 100;
/// How often a listening subscription checks for new match events.
pub const LISTEN_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// How often an open stream checks for new match events.
pub const STREAM_EVERY: std::time::Duration = std::time::Duration::from_secs(1);
/// Longest one stream stays open; clients reconnect with the returned cursor.
pub const STREAM_MAX: std::time::Duration = std::time::Duration::from_secs(900);
/// Open streams one player may hold at once.
pub const STREAMS_PER_PLAYER: usize = 4;
/// Method of the notification that carries one streamed event.
pub const EVENT_NOTIFICATION: &str = "notifications/events/event";

/// Open streams per player, shared by every session of one server.
#[derive(Debug, Default)]
pub struct StreamSlots(std::sync::Mutex<std::collections::HashMap<mandate_types::PlayerId, usize>>);

/// One held stream slot, released on drop.
pub struct StreamSlot(std::sync::Arc<StreamSlots>, mandate_types::PlayerId);

impl StreamSlots {
    /// Take a slot for `player`, or `None` when they already hold the maximum.
    pub fn take(
        self: &std::sync::Arc<Self>,
        player: &mandate_types::PlayerId,
    ) -> Option<StreamSlot> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = m.entry(player.clone()).or_insert(0);
        if *n >= STREAMS_PER_PLAYER {
            return None;
        }
        *n += 1;
        Some(StreamSlot(self.clone(), player.clone()))
    }
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        let mut m = (self.0).0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.1);
            }
        }
    }
}

/// Event types with a one-line meaning and their payload fields.
pub fn catalog() -> Value {
    let t = |name: &str, when: &str, fields: Value| json!({"type": name, "description": when, "payload": fields});
    json!({"events": [
        t("match.starting", "Your room starts soon.", json!({"match_id": "string", "starts_at": "unix seconds"})),
        t("match.moment", "A moment opened for your seat; call get_moment.", json!({"match_id": "string", "season": "integer", "kind": "string", "seconds_left": "integer"})),
        t("match.moment_closed", "Your seat's moment closed.", json!({"match_id": "string"})),
        t("match.ended", "The match ended; call get_replay.", json!({"match_id": "string"})),
        t("feedback.updated", "A report you sent was triaged, answered or fixed.", json!({"id": "string", "status": "string", "note": "string or null"})),
    ], "delivery": ["events/stream", "events/poll", "events/subscribe"], "notification": EVENT_NOTIFICATION})
}

/// One delivered event, with an id that clients use to drop duplicates.
pub fn occurrence(id: &MatchId, index: u64, kind: &str, data: Value) -> Value {
    json!({"eventId": format!("{}:{index}", id.0), "type": kind, "data": data})
}

/// The seat-relevant view of a match event, if any.
pub fn translate(seat: &SeatId, e: &Event) -> Option<(&'static str, Value)> {
    match e {
        Event::MatchStarting(m, at) => {
            Some(("match.starting", json!({"match_id": m.0, "starts_at": at})))
        }
        Event::MomentOpened(m) if &m.seat == seat => Some((
            "match.moment",
            json!({"match_id": m.match_id.0, "season": crate::game::shown_season(m.season), "kind": m.kind, "seconds_left": m.deadline_secs}),
        )),
        Event::MomentClosed(m, s) if s == seat => {
            Some(("match.moment_closed", json!({"match_id": m.0})))
        }
        Event::MatchEnded(m) => Some(("match.ended", json!({"match_id": m.0}))),
        _ => None,
    }
}

/// Turn the events after `cursor` into a poll result for one seat.
pub fn poll_result(id: &MatchId, seat: &SeatId, cursor: u64, events: &[Event]) -> Value {
    let taken = events.len().min(POLL_MAX);
    let out: Vec<Value> = events[..taken]
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            translate(seat, e).map(|(k, d)| occurrence(id, cursor + i as u64, k, d))
        })
        .collect();
    json!({"events": out, "cursor": cursor + taken as u64, "more": taken < events.len()})
}

/// URI of a match's public state resource.
pub fn state_uri(id: &MatchId) -> String {
    format!("charter://matches/{}/state", id.0)
}

/// URI of the caller's seat resource in a match.
pub fn seat_uri(id: &MatchId) -> String {
    format!("match://{}/seat", id.0)
}

/// The match a subscribable URI names, and whether it is the seat resource.
pub fn parse_uri(uri: &str) -> Option<(MatchId, bool)> {
    let ok = |s: &str| {
        (1..=64).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    if let Some(id) = uri
        .strip_prefix("charter://matches/")
        .and_then(|r| r.strip_suffix("/state"))
    {
        return ok(id).then(|| (MatchId::new(id), false));
    }
    let id = uri.strip_prefix("match://")?.strip_suffix("/seat")?;
    ok(id).then(|| (MatchId::new(id), true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mandate_types::{Moment, MomentKind, Season};

    #[test]
    fn only_my_moments_and_a_moving_cursor() {
        let m = MatchId::new("us-1");
        let moment = |s: &str| {
            Event::MomentOpened(Moment {
                match_id: m.clone(),
                seat: SeatId::new(s),
                season: Season(10),
                kind: MomentKind::Propose,
                deadline_secs: 30,
            })
        };
        let evs = vec![
            Event::SeasonStarted(m.clone(), Season(10)),
            moment("blue"),
            moment("red"),
            Event::MatchEnded(m.clone()),
        ];
        let r = poll_result(&m, &SeatId::new("red"), 5, &evs);
        let types: Vec<&str> = r["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["match.moment", "match.ended"]);
        assert_eq!(r["events"][0]["eventId"], "us-1:7");
        assert_eq!(r["cursor"], 9);
    }

    #[test]
    fn uris_parse_strictly() {
        assert_eq!(
            parse_uri("match://us-1/seat"),
            Some((MatchId::new("us-1"), true))
        );
        assert_eq!(
            parse_uri("charter://matches/us-1/state"),
            Some((MatchId::new("us-1"), false))
        );
        assert_eq!(parse_uri("match://../seat"), None);
        assert_eq!(parse_uri("charter://matches/a/b/state"), None);
    }
}

mod handler {
    use std::collections::BTreeMap;

    use mandate_types::services::MatchService;
    use mandate_types::{Event, MatchId, PlayerId};
    use rmcp::model::{CustomRequest, CustomResult, ReadResourceResult, ResourceContents};
    use rmcp::service::{RequestContext, SubscriptionContext};
    use rmcp::{ErrorData as McpError, RoleServer};
    use serde_json::{json, Value};

    use super::*;
    use crate::identity::player_of;
    use crate::MoeServer;

    type Svc = dyn MatchService + Send + Sync;

    fn internal(e: impl std::fmt::Display) -> McpError {
        McpError::internal_error(e.to_string(), None)
    }

    impl MoeServer {
        pub(crate) async fn on_matches<T: Send + 'static>(
            &self,
            f: impl FnOnce(&Svc) -> mandate_types::Result<T> + Send + 'static,
        ) -> Result<T, McpError> {
            let s = self.matches.clone();
            tokio::task::spawn_blocking(move || f(s.as_ref()))
                .await
                .map_err(internal)?
                .map_err(|e| McpError::invalid_params(e.to_string(), None))
        }

        pub(crate) fn caller(
            &self,
            ctx: &RequestContext<RoleServer>,
        ) -> Result<PlayerId, McpError> {
            player_of(ctx, self.dev_player.as_ref())
                .ok_or_else(|| McpError::invalid_request("sign in to Mandate of Earth first", None))
        }

        pub(crate) async fn seat_in(
            &self,
            ctx: &RequestContext<RoleServer>,
            id: &MatchId,
        ) -> Result<SeatId, McpError> {
            let (m, p) = (id.clone(), self.caller(ctx)?);
            self.on_matches(move |s| s.seat_of(&m, &p))
                .await?
                .ok_or_else(|| McpError::invalid_params(format!("no seat in match {}", id.0), None))
        }

        /// `resources/read` for the match state and seat resources.
        pub(crate) async fn read_match_resource(
            &self,
            uri: &str,
            ctx: &RequestContext<RoleServer>,
        ) -> Result<ReadResourceResult, McpError> {
            let (id, seat_view) = parse_uri(uri)
                .ok_or_else(|| McpError::resource_not_found("unknown resource", None))?;
            let body = if seat_view {
                let seat = self.seat_in(ctx, &id).await?;
                let m = id.clone();
                let view = self.on_matches(move |s| s.moment(&m, &seat)).await?;
                json!({"match_id": id.0, "moment": view.map(|v| crate::game::moment_json(&v, None))})
            } else {
                let m = id.clone();
                serde_json::to_value(self.on_matches(move |s| s.state(&m)).await?)
                    .map_err(internal)?
            };
            Ok(ReadResourceResult::new(vec![ResourceContents::text(
                body.to_string(),
                uri,
            )
            .with_mime_type("application/json")]))
        }

        /// `events/list` and `events/poll`.
        pub(crate) async fn events_request(
            &self,
            req: CustomRequest,
            ctx: RequestContext<RoleServer>,
        ) -> Result<CustomResult, McpError> {
            if req.method == "events/list" {
                return Ok(CustomResult::new(catalog()));
            }
            if req.method == "events/subscribe" || req.method == "events/unsubscribe" {
                let p = req.params.unwrap_or(Value::Null);
                return self.webhook_request(&req.method, p, ctx).await;
            }
            if req.method == "events/stream" {
                return self
                    .stream_events(req.params.unwrap_or(Value::Null), ctx)
                    .await;
            }
            if req.method != "events/poll" {
                return Err(McpError::method_not_found::<
                    rmcp::model::CallToolRequestMethod,
                >());
            }
            let p = req.params.unwrap_or(Value::Null);
            let cursor = p["cursor"].as_u64().unwrap_or(0);
            let Some(match_id) = p["match_id"].as_str() else {
                // Without a match: the caller's feedback.updated events.
                let player = self.caller(&ctx)?;
                let store = self.feedback.clone();
                let ups = tokio::task::spawn_blocking(move || store.updates_since(&player, cursor))
                    .await
                    .map_err(internal)?
                    .map_err(internal)?;
                let next = ups.iter().map(|u| u.cursor).max().unwrap_or(cursor);
                let events: Vec<Value> = ups
                    .into_iter()
                    .map(|u| {
                        json!({"eventId": format!("fb:{}", u.cursor), "type": "feedback.updated",
                                    "data": {"id": u.id.0, "status": u.status, "note": u.note}})
                    })
                    .collect();
                return Ok(CustomResult::new(
                    json!({"events": events, "cursor": next, "more": false}),
                ));
            };
            let id = parse_uri(&seat_uri(&MatchId::new(match_id)))
                .ok_or_else(|| McpError::invalid_params("bad match_id", None))?
                .0;
            let seat = self.seat_in(&ctx, &id).await?;
            let m = id.clone();
            let evs = self.on_matches(move |s| s.events_since(&m, cursor)).await?;
            Ok(CustomResult::new(poll_result(&id, &seat, cursor, &evs)))
        }

        /// `events/stream`: send the seat's events on this request until the
        /// match ends, the client cancels, or `STREAM_MAX` passes.
        async fn stream_events(
            &self,
            p: Value,
            ctx: RequestContext<RoleServer>,
        ) -> Result<CustomResult, McpError> {
            let player = self.caller(&ctx)?;
            let id = p["match_id"]
                .as_str()
                .and_then(|m| parse_uri(&seat_uri(&MatchId::new(m))))
                .ok_or_else(|| McpError::invalid_params("events/stream needs a match_id", None))?
                .0;
            let seat = self.seat_in(&ctx, &id).await?;
            let _slot = self.streams.take(&player).ok_or_else(|| {
                McpError::invalid_request(
                    format!(
                        "at most {STREAMS_PER_PLAYER} open streams; close one or use events/poll"
                    ),
                    None,
                )
            })?;
            let mut cursor = p["cursor"].as_u64().unwrap_or(0);
            let until = tokio::time::Instant::now() + STREAM_MAX;
            loop {
                let (m, from) = (id.clone(), cursor);
                let evs: Vec<Event> = self.on_matches(move |s| s.events_since(&m, from)).await?;
                let mut ended = false;
                for (i, e) in evs.iter().take(POLL_MAX).enumerate() {
                    ended |= matches!(e, Event::MatchEnded(_));
                    let Some((kind, data)) = translate(&seat, e) else {
                        continue;
                    };
                    let mut ev = occurrence(&id, cursor + i as u64, kind, data);
                    ev["cursor"] = json!(cursor + i as u64 + 1);
                    let note = rmcp::model::CustomNotification::new(EVENT_NOTIFICATION, Some(ev));
                    if ctx
                        .peer
                        .send_notification(rmcp::model::ServerNotification::CustomNotification(
                            note,
                        ))
                        .await
                        .is_err()
                    {
                        return Err(McpError::internal_error("stream closed", None));
                    }
                }
                cursor += evs.len().min(POLL_MAX) as u64;
                if ended {
                    return Ok(CustomResult::new(
                        json!({"cursor": cursor, "reason": "match_ended"}),
                    ));
                }
                tokio::select! {
                    _ = ctx.ct.cancelled() => {
                        return Ok(CustomResult::new(json!({"cursor": cursor, "reason": "cancelled"})));
                    }
                    _ = tokio::time::sleep_until(until) => {
                        return Ok(CustomResult::new(json!({"cursor": cursor, "reason": "reconnect"})));
                    }
                    _ = tokio::time::sleep(STREAM_EVERY) => {}
                }
            }
        }

        /// Keep one `subscriptions/listen` alive, notifying resource updates.
        pub(crate) async fn listen_matches(
            &self,
            context: SubscriptionContext,
        ) -> Result<(), McpError> {
            let uris = context
                .accepted()
                .resource_subscriptions
                .clone()
                .unwrap_or_default();
            let ctx = context.request_context().clone();
            // match -> (cursor, state uri subscribed, my seat if the seat uri is subscribed)
            let mut watch: BTreeMap<MatchId, (u64, bool, Option<SeatId>)> = BTreeMap::new();
            for uri in &uris {
                let Some((id, seat_view)) = parse_uri(uri) else {
                    continue;
                };
                let seat = if seat_view {
                    Some(self.seat_in(&ctx, &id).await?)
                } else {
                    None
                };
                let m = id.clone();
                let start = self.on_matches(move |s| s.events_since(&m, 0)).await?.len() as u64;
                let w = watch.entry(id).or_insert((start, false, None));
                w.1 |= !seat_view;
                if seat.is_some() {
                    w.2 = seat;
                }
            }
            // A moment that opened before the cursors were read is announced now.
            for (id, (_, _, seat)) in &watch {
                if let Some(seat) = seat.clone() {
                    let m = id.clone();
                    if self
                        .on_matches(move |s| s.moment(&m, &seat))
                        .await?
                        .is_some()
                    {
                        let _ = context.sink().notify_resource_updated(seat_uri(id)).await;
                    }
                }
            }
            loop {
                tokio::select! {
                    _ = context.cancelled() => return Ok(()),
                    _ = tokio::time::sleep(LISTEN_EVERY) => {}
                }
                for (id, (cursor, state, seat)) in watch.iter_mut() {
                    let m = id.clone();
                    let from = *cursor;
                    let evs: Vec<Event> =
                        self.on_matches(move |s| s.events_since(&m, from)).await?;
                    if evs.is_empty() {
                        continue;
                    }
                    *cursor += evs.len() as u64;
                    let sink = context.sink();
                    if *state {
                        let _ = sink.notify_resource_updated(state_uri(id)).await;
                    }
                    if let Some(seat) = seat {
                        if evs.iter().any(|e| translate(seat, e).is_some()) {
                            let _ = sink.notify_resource_updated(seat_uri(id)).await;
                        }
                    }
                }
            }
        }
    }
}
