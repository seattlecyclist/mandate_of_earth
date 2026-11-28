//! report_feedback: first-time consent over each client capability.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use mandate_mcp_gateway::feedback::CONSENT_KEY;
use mandate_mcp_gateway::MoeServer;
use mandate_types::PlayerId;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientCapabilities, ClientConfig,
    ElicitRequestParams, ElicitResult, ElicitationAction, Implementation, InputResponses,
    ProtocolVersion, RequestMetaObject,
};
use rmcp::service::{RequestContext, RunningService};
use rmcp::{ClientHandler, ErrorData, RoleClient, ServiceExt};
use serde_json::json;

/// A client whose user answers every consent form the same way.
#[derive(Clone)]
struct Player {
    approve: Option<bool>,
    asked: Arc<AtomicUsize>,
}

impl ClientHandler for Player {
    fn get_info(&self) -> ClientConfig {
        let caps = if self.approve.is_some() {
            ClientCapabilities::builder().enable_elicitation().build()
        } else {
            ClientCapabilities::default()
        };
        ClientConfig::new(caps, Implementation::new("test-client", "1.0"))
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let ElicitRequestParams::FormElicitationParams { message, .. } = request else {
            panic!("expected a form");
        };
        assert!(message.contains("Is it OK if I send this feedback?"));
        assert!(message.contains("Moment timer froze"));
        Ok(match self.approve {
            Some(true) => {
                ElicitResult::new(ElicitationAction::Accept).with_content(json!({"approve": true}))
            }
            _ => ElicitResult::new(ElicitationAction::Decline),
        })
    }
}

async fn connect(approve: Option<bool>) -> (RunningService<RoleClient, Player>, Arc<AtomicUsize>) {
    let (s, c) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let server = MoeServer::new().with_dev_player(PlayerId::new("p1"));
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let asked = Arc::new(AtomicUsize::new(0));
    let client = Player {
        approve,
        asked: asked.clone(),
    }
    .serve(c)
    .await
    .unwrap();
    (client, asked)
}

fn report(summary: &str) -> CallToolRequestParams {
    let args = json!({"kind": "bug", "summary": summary, "details": "Season 10, moment m3."});
    CallToolRequestParams::new("report_feedback").with_arguments(args.as_object().unwrap().clone())
}

fn text(r: &CallToolResult) -> String {
    serde_json::to_string(&r.content).unwrap()
}

#[tokio::test]
async fn approve_once_then_straight_through() {
    let (client, asked) = connect(Some(true)).await;
    let r = client
        .call_tool(report("Moment timer froze"))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(false), "{}", text(&r));
    assert!(text(&r).contains("saved"));
    let r = client
        .call_tool(report("Moment timer froze again"))
        .await
        .unwrap();
    assert!(text(&r).contains("saved"));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "asked only the first time");
}

#[tokio::test]
async fn reject_discards_and_stops_retries() {
    let (client, asked) = connect(Some(false)).await;
    let r = client
        .call_tool(report("Moment timer froze"))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("Do not call report_feedback again"));
    let r = client
        .call_tool(report("Moment timer froze"))
        .await
        .unwrap();
    assert!(text(&r).contains("declined"));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "never asked twice");
}

#[tokio::test]
async fn no_elicitation_gets_consent_link() {
    let (client, _) = connect(None).await;
    let r = client
        .call_tool(report("Moment timer froze"))
        .await
        .unwrap();
    assert!(
        text(&r).contains("https://mandateofearth.com/consent/"),
        "{}",
        text(&r)
    );
}

#[tokio::test]
async fn caps_are_enforced() {
    let (client, asked) = connect(Some(true)).await;
    let r = client.call_tool(report(&"x".repeat(141))).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

fn modern(mut p: CallToolRequestParams) -> CallToolRequestParams {
    let mut meta = RequestMetaObject::new();
    meta.set_protocol_version(ProtocolVersion::V_2026_07_28);
    meta.set_client_capabilities(ClientCapabilities::builder().enable_elicitation().build());
    meta.set_client_info(Implementation::new("modern-client", "2.0"));
    p.meta = Some(meta);
    p
}

#[tokio::test]
async fn modern_clients_get_input_required_bound_to_the_report() {
    let (client, asked) = connect(Some(true)).await;
    let CallToolResponse::InputRequired(ir) = client
        .call_tool_once(modern(report("Moment timer froze")))
        .await
        .unwrap()
    else {
        panic!("expected input_required");
    };
    assert!(ir
        .input_requests
        .as_ref()
        .unwrap()
        .contains_key(CONSENT_KEY));
    let state = ir.request_state.clone().unwrap();
    let yes = InputResponses::from([(
        CONSENT_KEY.to_owned(),
        json!({"action": "accept", "content": {"approve": true}}),
    )]);

    // A forged state, or the real state replayed for a different report, is refused.
    let mut forged = modern(report("Moment timer froze"));
    forged.input_responses = Some(yes.clone());
    forged.request_state = Some("rs1.forged".into());
    let CallToolResponse::Complete(r) = client.call_tool_once(forged).await.unwrap() else {
        panic!()
    };
    assert_eq!(r.is_error, Some(true));
    let mut other = modern(report("Something else"));
    other.input_responses = Some(yes.clone());
    other.request_state = Some(state.clone());
    let CallToolResponse::Complete(r) = client.call_tool_once(other).await.unwrap() else {
        panic!()
    };
    assert!(text(&r).contains("does not match"));

    let mut retry = modern(report("Moment timer froze"));
    retry.input_responses = Some(yes);
    retry.request_state = Some(state);
    let CallToolResponse::Complete(r) = client.call_tool_once(retry).await.unwrap() else {
        panic!()
    };
    assert!(text(&r).contains("saved"), "{}", text(&r));
    assert_eq!(
        asked.load(Ordering::SeqCst),
        0,
        "no server-to-client request on 2026-07-28"
    );
}
