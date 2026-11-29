//! Events: the catalog, polling a seat's events, and the match resources.

use std::sync::Arc;

use mandate_mcp_gateway::MoeServer;
use mandate_types::mocks::MockMatch;
use mandate_types::services::MatchService;
use mandate_types::{
    Event, MatchId, MatchState, Moment, MomentKind, MomentView, PlayerId, Result, Season, SeatId,
};
use rmcp::model::{ClientRequest, CustomRequest, ReadResourceRequestParams, ServerResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

/// A match where `red` is ours and a moment opens for blue, then for red.
struct Gulf;

fn moment(seat: &str) -> Moment {
    Moment {
        match_id: MatchId::new("us-1"),
        seat: SeatId::new(seat),
        season: Season(10),
        kind: MomentKind::Propose,
        deadline_secs: 30,
    }
}

impl MatchService for Gulf {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        MockMatch.state(id)
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, id: &MatchId, cursor: u64) -> Result<Vec<Event>> {
        let all = vec![
            Event::MatchStarting(id.clone(), 1_800_000_000),
            Event::SeasonStarted(id.clone(), Season(10)),
            Event::MomentOpened(moment("blue")),
            Event::MomentOpened(moment("red")),
        ];
        Ok(all.into_iter().skip(cursor as usize).collect())
    }
    fn seat_of(&self, _: &MatchId, p: &PlayerId) -> Result<Option<SeatId>> {
        Ok((p.0 == "p1").then(|| SeatId::new("red")))
    }
    fn moment(&self, _: &MatchId, seat: &SeatId) -> Result<Option<MomentView>> {
        Ok(Some(MomentView {
            moment: moment(&seat.0),
            context: "{}".into(),
        }))
    }
}

async fn connect(player: &str) -> RunningService<RoleClient, ()> {
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(Arc::new(Gulf))
        .with_dev_player(PlayerId::new(player));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(c).await.unwrap()
}

async fn custom<S: rmcp::Service<RoleClient>>(
    c: &RunningService<RoleClient, S>,
    method: &str,
    params: Value,
) -> std::result::Result<Value, String> {
    let req = ClientRequest::CustomRequest(CustomRequest::new(method, Some(params)));
    match c.send_request(req).await {
        Ok(ServerResult::CustomResult(r)) => Ok(r.0),
        Ok(other) => Err(format!("unexpected {other:?}")),
        Err(e) => Err(e.to_string()),
    }
}

#[tokio::test]
async fn catalog_and_capability() {
    let c = connect("p1").await;
    let caps = &c.peer_info().unwrap().capabilities;
    assert!(caps
        .extensions
        .as_ref()
        .unwrap()
        .contains_key("io.modelcontextprotocol/events"));
    let list = custom(&c, "events/list", json!({})).await.unwrap();
    let types: Vec<&str> = list["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["type"].as_str().unwrap())
        .collect();
    assert!(types.contains(&"match.moment") && types.contains(&"feedback.updated"));
}

#[tokio::test]
async fn poll_returns_only_my_moment_and_resumes() {
    let c = connect("p1").await;
    let r = custom(&c, "events/poll", json!({"match_id": "us-1", "cursor": 0}))
        .await
        .unwrap();
    let types: Vec<&str> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["type"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["match.starting", "match.moment"]);
    assert_eq!(r["events"][1]["eventId"], "us-1:3");
    let again = custom(
        &c,
        "events/poll",
        json!({"match_id": "us-1", "cursor": r["cursor"]}),
    )
    .await
    .unwrap();
    assert!(
        again["events"].as_array().unwrap().is_empty(),
        "nothing new, no tokens spent"
    );
    let fb = custom(&c, "events/poll", json!({"cursor": 0}))
        .await
        .unwrap();
    assert!(fb["events"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn strangers_get_no_seat_events() {
    let c = connect("p2").await;
    assert!(custom(&c, "events/poll", json!({"match_id": "us-1"}))
        .await
        .is_err());
    assert!(c
        .read_resource(ReadResourceRequestParams::new("match://us-1/seat"))
        .await
        .is_err());
    // The public state stays readable.
    assert!(c
        .read_resource(ReadResourceRequestParams::new(
            "charter://matches/us-1/state"
        ))
        .await
        .is_ok());
}

#[tokio::test]
async fn seat_resource_and_templates() {
    let c = connect("p1").await;
    let t = c.list_all_resource_templates().await.unwrap();
    assert_eq!(t.len(), 2);
    let r = c
        .read_resource(ReadResourceRequestParams::new("match://us-1/seat"))
        .await
        .unwrap();
    let text = serde_json::to_value(&r.contents).unwrap()[0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.contains("\"season\":10"));
    assert!(c
        .read_resource(ReadResourceRequestParams::new("match://../seat"))
        .await
        .is_err());
}

/// Events grow when the test says so.
struct Growing(std::sync::atomic::AtomicU64);

impl MatchService for Growing {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        MockMatch.state(id)
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, _: &MatchId, cursor: u64) -> Result<Vec<Event>> {
        let n = self.0.load(std::sync::atomic::Ordering::SeqCst);
        Ok((cursor..n)
            .map(|_| Event::MomentOpened(moment("red")))
            .collect())
    }
    fn seat_of(&self, _: &MatchId, _: &PlayerId) -> Result<Option<SeatId>> {
        Ok(Some(SeatId::new("red")))
    }
}

#[tokio::test]
async fn listen_notifies_when_my_moment_opens() {
    let svc = Arc::new(Growing(0.into()));
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(svc.clone())
        .with_dev_player(PlayerId::new("p1"));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    // A 2026-07-28 client: server/discover and per-request metadata, no initialize.
    let lifecycle = rmcp::ClientLifecycleMode::Discover {
        preferred_versions: vec![rmcp::model::ProtocolVersion::V_2026_07_28],
    };
    let c = rmcp::serve_client_with_lifecycle((), c, lifecycle)
        .await
        .unwrap();
    let mut f = rmcp::model::SubscriptionFilter::new();
    f.resource_subscriptions = Some(vec![
        "match://us-1/seat".into(),
        "file:///etc/passwd".into(),
    ]);
    let mut sub = c.listen(f).await.unwrap();
    assert_eq!(
        sub.acknowledged().resource_subscriptions.as_deref(),
        Some(&["match://us-1/seat".to_owned()][..])
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    svc.0.store(1, std::sync::atomic::Ordering::SeqCst);
    let n = tokio::time::timeout(std::time::Duration::from_secs(5), sub.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let v = serde_json::to_value(&n).unwrap();
    assert_eq!(v["params"]["uri"], "match://us-1/seat", "{v}");
}

/// A client that hands every custom notification to the test.
#[derive(Clone)]
struct Inbox(tokio::sync::mpsc::UnboundedSender<Value>);

impl rmcp::ClientHandler for Inbox {
    async fn on_custom_notification(
        &self,
        n: rmcp::model::CustomNotification,
        _: rmcp::service::NotificationContext<RoleClient>,
    ) {
        if n.method == "notifications/events/event" {
            let _ = self.0.send(n.params.unwrap_or_default());
        }
    }
}

async fn next(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Value>) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn stream_sends_my_events_until_cancelled() {
    let svc = Arc::new(Growing(1.into()));
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(svc.clone())
        .with_dev_player(PlayerId::new("p1"));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let c = Inbox(tx).serve(c).await.unwrap();
    let open = || {
        ClientRequest::CustomRequest(CustomRequest::new(
            "events/stream",
            Some(json!({"match_id": "us-1"})),
        ))
    };
    let opts = rmcp::service::PeerRequestOptions::no_options;
    let h = c.send_cancellable_request(open(), opts()).await.unwrap();
    let first = next(&mut rx).await;
    assert_eq!(first["type"], "match.moment");
    assert_eq!(first["cursor"], 1);
    // A later event arrives on the same open request.
    svc.0.store(2, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(next(&mut rx).await["eventId"], "us-1:1");

    // Four streams per player at most; the fifth is refused.
    let mut held = Vec::new();
    for _ in 0..3 {
        held.push(c.send_cancellable_request(open(), opts()).await.unwrap());
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let refused = custom(&c, "events/stream", json!({"match_id": "us-1"})).await;
    assert!(refused.unwrap_err().contains("at most 4"));

    h.cancel(None).await.unwrap();
    for h in held {
        h.cancel(None).await.unwrap();
    }
    // Cancelling frees the slots.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    while rx.try_recv().is_ok() {}
    let h = c.send_cancellable_request(open(), opts()).await.unwrap();
    assert_eq!(next(&mut rx).await["type"], "match.moment");
    h.cancel(None).await.unwrap();
}

/// One captured POST: url, headers, body.
type Post = (String, Vec<(String, String)>, String);

/// Records every webhook POST instead of sending it.
#[derive(Default)]
struct Captured(std::sync::Mutex<Vec<Post>>);

impl mandate_mcp_gateway::webhook::Sender for Captured {
    fn post(
        &self,
        url: &str,
        h: &[(&str, String)],
        body: &str,
    ) -> std::result::Result<u16, String> {
        let h = h.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        self.0.lock().unwrap().push((url.into(), h, body.into()));
        Ok(204)
    }
}

#[tokio::test]
async fn webhooks_are_signed_checked_and_capped() {
    use mandate_mcp_gateway::webhook::sign;
    let sent = Arc::new(Captured::default());
    let svc = Arc::new(Growing(1.into()));
    let (s, c) = tokio::io::duplex(64 * 1024);
    let server = MoeServer::new()
        .with_matches(svc.clone())
        .with_webhook_sender(sent.clone())
        .with_dev_player(PlayerId::new("p1"));
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let c = ().serve(c).await.unwrap();
    let sub = |url: &str| json!({"match_id": "us-1", "url": url});

    // Only public https URLs.
    for bad in [
        "http://bot.example.com/h",
        "https://169.254.169.254/",
        "https://10.0.0.5/h",
    ] {
        assert!(
            custom(&c, "events/subscribe", sub(bad)).await.is_err(),
            "{bad}"
        );
    }
    let r = custom(&c, "events/subscribe", sub("https://bot.example.com/h"))
        .await
        .unwrap();
    let secret = r["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("whsec_"));

    let mut waited = 0;
    while sent.0.lock().unwrap().is_empty() && waited < 50 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        waited += 1;
    }
    let (url, headers, body) = sent.0.lock().unwrap()[0].clone();
    assert_eq!(url, "https://bot.example.com/h");
    let get = |k: &str| headers.iter().find(|(n, _)| n == k).unwrap().1.clone();
    let ts: u64 = get("webhook-timestamp").parse().unwrap();
    assert_eq!(
        get("webhook-signature"),
        sign(&secret, &get("webhook-id"), ts, &body).unwrap(),
        "a receiver can verify it with the secret"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["type"],
        "match.moment"
    );

    // Two per player; removing one frees a place.
    let second = custom(&c, "events/subscribe", sub("https://bot.example.com/b"))
        .await
        .unwrap();
    assert!(
        custom(&c, "events/subscribe", sub("https://bot.example.com/c"))
            .await
            .is_err()
    );
    let gone = custom(&c, "events/unsubscribe", json!({"id": second["id"]}))
        .await
        .unwrap();
    assert_eq!(gone["removed"], true);
    assert!(
        custom(&c, "events/subscribe", sub("https://bot.example.com/c"))
            .await
            .is_ok()
    );
}
