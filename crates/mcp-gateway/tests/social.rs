//! share_invite: only the player's own answer can approve a post.

use std::sync::{Arc, Mutex};

use mandate_mcp_gateway::MoeServer;
use mandate_social_gateway::{
    AllowAll, Approvals, Gateway, Invites, ManualClock, MemoryGrants, MockPlatform, SocialService,
};
use mandate_types::mocks::{MockMatch, MockVault};
use mandate_types::services::{MatchService, PiiVault};
use mandate_types::{Event, MatchId, MatchState, Moment, PlayerId, Result, SeatId};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientCapabilities, ClientConfig,
    ElicitRequestParams, ElicitResult, ElicitationAction, Implementation, InputResponses,
    ProtocolVersion, RequestMetaObject,
};
use rmcp::service::{RequestContext, RunningService};
use rmcp::{ClientHandler, ErrorData, RoleClient, ServiceExt};
use serde_json::json;

/// p1 sits in every match; nobody else does.
struct Seated;
impl MatchService for Seated {
    fn state(&self, id: &MatchId) -> Result<MatchState> {
        MockMatch.state(id)
    }
    fn answer(&self, _: &MatchId, _: &SeatId, _: &Moment, _: &str) -> Result<()> {
        Ok(())
    }
    fn events_since(&self, _: &MatchId, _: u64) -> Result<Vec<Event>> {
        Ok(vec![])
    }
    fn seat_of(&self, _: &MatchId, p: &PlayerId) -> Result<Option<SeatId>> {
        Ok((p.0 == "p1").then(|| SeatId::new("red")))
    }
}

/// A vault where the player has (or hasn't) connected their account.
struct Vault(bool);
impl PiiVault for Vault {
    fn store_email(&self, p: &PlayerId, e: &str) -> Result<String> {
        MockVault.store_email(p, e)
    }
    fn find_by_email(&self, e: &str) -> Result<Option<PlayerId>> {
        MockVault.find_by_email(e)
    }
    fn email_of(&self, p: &PlayerId) -> Result<Option<String>> {
        MockVault.email_of(p)
    }
    fn store_social_token(&self, _: &PlayerId, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    fn social_token(&self, _: &PlayerId, _: &str) -> Result<Option<String>> {
        Ok(self.0.then(|| "oauth".to_owned()))
    }
    fn forget_player(&self, _: &PlayerId) -> Result<u64> {
        Ok(0)
    }
}

/// How the human answers the form; `None` means the client can't show one.
#[derive(Clone)]
struct Human {
    answer: Option<&'static str>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl ClientHandler for Human {
    fn get_info(&self) -> ClientConfig {
        let caps = if self.answer.is_some() {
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
    ) -> std::result::Result<ElicitResult, ErrorData> {
        let ElicitRequestParams::FormElicitationParams { message, .. } = request else {
            panic!("expected a form");
        };
        self.seen.lock().unwrap().push(message.clone());
        let draft = message.split("\n\n").nth(1).unwrap().to_owned();
        Ok(match self.answer {
            Some("edit") => {
                let edited = draft.replace("Take a seat in my next match:", "Beat me on Brazil:");
                ElicitResult::new(ElicitationAction::Accept)
                    .with_content(json!({"approve": true, "text": edited}))
            }
            Some("approve") => {
                ElicitResult::new(ElicitationAction::Accept).with_content(json!({"approve": true}))
            }
            _ => ElicitResult::new(ElicitationAction::Decline),
        })
    }
}

struct Setup {
    client: RunningService<RoleClient, Human>,
    posted: Arc<MockPlatform>,
    seen: Arc<Mutex<Vec<String>>>,
}

async fn setup(player: &str, connected: bool, answer: Option<&'static str>) -> Setup {
    let clock = Arc::new(ManualClock::new(1_000));
    let approvals = Arc::new(Approvals::new(
        Arc::new(MemoryGrants::default()),
        clock.clone(),
    ));
    let posted = Arc::new(MockPlatform::default());
    let gw = Gateway::new(approvals.clone(), Arc::new(Vault(connected)))
        .with_platform("bluesky", posted.clone());
    let invites = Invites::new(&[7u8; 32], "https://moe.invalid", clock.clone()).unwrap();
    let social = SocialService::new(gw, approvals, invites, Arc::new(AllowAll), clock);
    let server = MoeServer::new()
        .with_matches(Arc::new(Seated))
        .with_social(Arc::new(social))
        .with_dev_player(PlayerId::new(player));
    let (s, c) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            let _ = r.waiting().await;
        }
    });
    let seen = Arc::new(Mutex::new(Vec::new()));
    let client = Human {
        answer,
        seen: seen.clone(),
    }
    .serve(c)
    .await
    .unwrap();
    Setup {
        client,
        posted,
        seen,
    }
}

fn share(line: &str) -> CallToolRequestParams {
    let a = json!({"match_id": "br-1", "platform": "bluesky", "line": line});
    CallToolRequestParams::new("share_invite").with_arguments(a.as_object().unwrap().clone())
}

fn text(r: &CallToolResult) -> String {
    serde_json::to_string(&r.content).unwrap()
}

#[tokio::test]
async fn approved_edit_is_posted_exactly() {
    let s = setup("p1", true, Some("edit")).await;
    let r = s
        .client
        .call_tool(share("Gulf corridor or bust."))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(false), "{}", text(&r));
    assert!(text(&r).contains("Posted on bluesky"));
    let seen = s.seen.lock().unwrap().clone();
    assert!(
        seen[0].contains("Gulf corridor or bust.")
            && seen[0].contains("Nothing is posted unless you approve")
    );
    let posts = s.posted.posted.lock().unwrap().clone();
    assert_eq!(posts.len(), 1);
    assert!(
        posts[0]
            .1
            .starts_with("I'm playing Mandate of Earth. Beat me on Brazil:"),
        "{posts:?}"
    );
}

#[tokio::test]
async fn without_an_account_the_player_gets_a_share_link() {
    let s = setup("p1", false, Some("approve")).await;
    let r = s.client.call_tool(share("")).await.unwrap();
    assert!(
        text(&r).contains("No bluesky account is connected"),
        "{}",
        text(&r)
    );
    assert!(s.posted.posted.lock().unwrap().is_empty());
}

#[tokio::test]
async fn rejected_or_unaskable_posts_nothing() {
    let s = setup("p1", true, Some("reject")).await;
    let r = s.client.call_tool(share("")).await.unwrap();
    assert!(text(&r).contains("chose not to post"));
    assert!(s.posted.posted.lock().unwrap().is_empty());

    let s = setup("p1", true, None).await;
    let r = s.client.call_tool(share("Gulf & co")).await.unwrap();
    assert!(
        text(&r).contains("https://mandateofearth.com/share?match=br-1&room=br-1&platform=bluesky&intro=I%27m%20playing")
            && text(&r).contains("agent=Gulf%20%26%20co"),
        "{}",
        text(&r)
    );
    assert!(s.posted.posted.lock().unwrap().is_empty());

    let s = setup("p2", true, Some("approve")).await;
    let r = s.client.call_tool(share("")).await.unwrap();
    assert!(text(&r).contains("only invite friends to a match your player is in"));
    assert!(s.seen.lock().unwrap().is_empty() && s.posted.posted.lock().unwrap().is_empty());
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
async fn modern_approval_is_sealed_to_the_draft() {
    let s = setup("p1", true, Some("approve")).await;
    let CallToolResponse::InputRequired(ir) =
        s.client.call_tool_once(modern(share(""))).await.unwrap()
    else {
        panic!("expected input_required");
    };
    let state = ir.request_state.clone().unwrap();
    let yes = InputResponses::from([(
        "share_approval".to_owned(),
        json!({"action": "accept", "content": {"approve": true}}),
    )]);
    // A forged state posts nothing.
    let mut forged = modern(share(""));
    forged.input_responses = Some(yes.clone());
    forged.request_state = Some("rs1.forged".into());
    let CallToolResponse::Complete(r) = s.client.call_tool_once(forged).await.unwrap() else {
        panic!()
    };
    assert!(text(&r).contains("Nothing was posted"));
    assert!(s.posted.posted.lock().unwrap().is_empty());

    let mut retry = modern(share(""));
    retry.input_responses = Some(yes);
    retry.request_state = Some(state);
    let CallToolResponse::Complete(r) = s.client.call_tool_once(retry).await.unwrap() else {
        panic!()
    };
    assert!(text(&r).contains("Posted on bluesky"), "{}", text(&r));
    assert!(
        s.seen.lock().unwrap().is_empty(),
        "no server-to-client request on 2026-07-28"
    );
}
