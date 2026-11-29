//! `share_invite`: an agent drafts a post inviting friends to its player's
//! match, and only the player's own answer can approve it (spec §26).
//!
//! The draft comes from `SocialService::draft_share` (ask limits, invite link,
//! content rules). It is shown to the player in a form the model cannot
//! answer: an `input_required` result on protocol 2026-07-28, or
//! `elicitation/create` on older clients. The player can approve, edit the
//! text or reject. On approval the gateway calls `approve_share`; with a
//! connected account it posts with the single-use token, otherwise it returns
//! the share link to open. A client that can't show the form gets a link to
//! the website's Share page instead, where the owner signs in and approves. Tool arguments can never approve anything.

use mandate_social_gateway::SHARE_PLATFORMS;
use rmcp::model::{
    ElicitRequest, ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationSchema,
    InputRequest, InputRequests, RequestStateCodec, SealOptions,
};

/// Key of the approval form in `inputRequests`.
pub const APPROVAL_KEY: &str = "share_approval";
/// How long a drafted post can wait for the player.
pub const APPROVAL_TTL: std::time::Duration = std::time::Duration::from_secs(600);
/// The fixed opening of every invite post.
pub const INTRO: &str = "I'm playing Mandate of Earth. Take a seat in my next match:";

/// `share_invite` arguments.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareArgs {
    /// The match to invite friends to.
    pub match_id: String,
    /// One of x, bluesky, threads, linkedin, reddit, facebook, whatsapp, discord.
    pub platform: String,
    /// Your line, up to 140 characters; links and mentions are removed.
    #[serde(default)]
    pub line: String,
}

/// What is sealed into the request state between the ask and the answer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    /// Network.
    pub platform: String,
    /// Drafted text.
    pub text: String,
    /// The invite link inside it.
    pub invite_link: String,
}

/// The website's Share page, where the owner approves a draft themselves.
pub const SHARE_PAGE: &str = "https://mandateofearth.com/share";

/// A Share page link for this draft; the page drafts it again for the owner.
pub fn share_page(match_id: &str, platform: &str, line: &str) -> String {
    let enc = |v: &str| {
        v.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    format!(
        "{SHARE_PAGE}?match={m}&room={m}&platform={}&intro={}&agent={}",
        enc(platform),
        enc(INTRO),
        enc(line),
        m = enc(match_id)
    )
}

/// Whether the platform has a share target.
pub fn known_platform(p: &str) -> bool {
    SHARE_PLATFORMS.contains(&p)
}

/// The form the player sees.
pub fn approval_request(p: &Pending) -> ElicitRequestParams {
    let schema = ElicitationSchema::builder()
        .required_bool_with("approve", |b| {
            b.title("Post this invite").with_default(false)
        })
        .optional_string_with("text", |s| {
            s.title("Edit the text (keep the link)").max_length(500)
        })
        .build()
        .expect("properties are declared");
    ElicitRequestParams::FormElicitationParams {
        meta: None,
        message: format!(
            "Your Mandate of Earth agent wants to post this on {}:\n\n{}\n\nNothing is posted unless you approve. You can edit the text first.",
            p.platform, p.text
        ),
        requested_schema: schema,
    }
}

/// The 2026-07-28 form request.
pub fn input_requests(p: &Pending) -> InputRequests {
    let req = InputRequest::Elicitation(ElicitRequest::new(approval_request(p)));
    InputRequests::from([(APPROVAL_KEY.to_owned(), req)])
}

/// The player's decision: `Some(text)` to post, `None` to reject.
pub fn decision(r: &ElicitResult, p: &Pending) -> Option<String> {
    if r.action != ElicitationAction::Accept {
        return None;
    }
    let c = r.content.as_ref()?;
    if !c.get("approve")?.as_bool()? {
        return None;
    }
    let edited = c.get("text").and_then(|v| v.as_str()).map(str::trim);
    Some(
        edited
            .filter(|t| !t.is_empty())
            .unwrap_or(&p.text)
            .to_owned(),
    )
}

fn binding(player: &mandate_types::PlayerId) -> Vec<u8> {
    format!("share-approval|{}", player.0).into_bytes()
}

/// Seal the draft for the retry, bound to the player.
pub fn seal(codec: &RequestStateCodec, player: &mandate_types::PlayerId, p: &Pending) -> String {
    let body = serde_json::to_vec(p).unwrap_or_default();
    let ad = binding(player);
    codec.seal_with(
        &body,
        &SealOptions::new().associated_data(&ad).ttl(APPROVAL_TTL),
    )
}

/// Open a sealed draft; `None` if forged, expired or another player's.
pub fn open(
    codec: &RequestStateCodec,
    state: &str,
    player: &mandate_types::PlayerId,
) -> Option<Pending> {
    let body = codec.open_with(state, &binding(player)).ok()?;
    serde_json::from_slice(&body).ok()
}

mod tools {
    use std::sync::Arc;

    use mandate_social_gateway::{ShareTarget, SocialService};
    use mandate_types::PlayerId;
    use rmcp::handler::server::tool::{InputResponses, RequestState};
    use rmcp::handler::server::wrapper::Parameters;
    use rmcp::model::{
        CallToolResponse, CallToolResult, ContentBlock, ElicitResult, InputRequiredResult,
    };
    use rmcp::service::RequestContext;
    use rmcp::{tool, tool_router, RoleServer};

    use super::*;
    use crate::identity::player_of;
    use crate::MoeServer;

    fn say(t: impl Into<String>) -> CallToolResponse {
        CallToolResult::success(vec![ContentBlock::text(t)]).into()
    }

    fn fail(t: impl Into<String>) -> CallToolResponse {
        CallToolResult::error(vec![ContentBlock::text(t)]).into()
    }

    async fn on<T: Send + 'static>(
        s: &Arc<SocialService>,
        f: impl FnOnce(&SocialService) -> mandate_types::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        let s = s.clone();
        tokio::task::spawn_blocking(move || f(&s))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }

    impl MoeServer {
        async fn settle(
            &self,
            social: &Arc<SocialService>,
            player: PlayerId,
            p: Pending,
            answer: &ElicitResult,
        ) -> CallToolResponse {
            let Some(text) = decision(answer, &p) else {
                let _ = on(social, move |s| s.reject_share(&player)).await;
                return say("Your player chose not to post. Don't ask again this match.");
            };
            let (pl, plat, t, link) = (
                player.clone(),
                p.platform.clone(),
                text.clone(),
                p.invite_link.clone(),
            );
            let approved = match on(social, move |s| s.approve_share(&pl, &plat, &t, &link)).await {
                Ok(a) => a,
                Err(e) => return fail(format!("The edited text was not accepted: {e}")),
            };
            let (plat, t, tok) = (p.platform.clone(), text, approved.token.clone());
            if let Ok(id) = on(social, move |s| s.post_share(&player, &plat, &t, &tok)).await {
                return say(format!("Posted on {} ({id}).", p.platform));
            }
            match approved.share {
                ShareTarget::Open(url) => say(format!(
                    "Approved. No {} account is connected, so give your player this link to post it themselves: {url}",
                    p.platform
                )),
                ShareTarget::Copy(t) => say(format!(
                    "Approved. Give your player this text to paste into {}:\n{t}",
                    p.platform
                )),
            }
        }
    }

    #[allow(missing_docs)]
    #[tool_router(router = social_router, vis = "pub(crate)")]
    impl MoeServer {
        #[tool(
            name = "share_invite",
            description = "Draft a post inviting your player's friends to a match. Your player sees the exact text and must approve it; nothing is posted without that. At most one ask per match.",
            annotations(
                title = "Draft an invite post",
                read_only_hint = false,
                destructive_hint = false,
                open_world_hint = true
            )
        )]
        async fn share_invite(
            &self,
            Parameters(a): Parameters<ShareArgs>,
            ctx: RequestContext<RoleServer>,
            InputResponses(responses): InputResponses,
            RequestState(state): RequestState,
        ) -> CallToolResponse {
            let Some(social) = self.social.clone() else {
                return fail("Sharing is not available yet.");
            };
            let Some(player) = player_of(&ctx, self.dev_player.as_ref()) else {
                return fail("Sign in to Mandate of Earth first.");
            };
            if !known_platform(&a.platform) {
                return fail(format!(
                    "platform must be one of {}",
                    SHARE_PLATFORMS.join(", ")
                ));
            }
            if let Some(answer) = responses.and_then(|mut m| m.remove(APPROVAL_KEY)) {
                let pending = state.and_then(|s| open(&self.share_codec, &s, &player));
                let (Some(p), Ok(answer)) =
                    (pending, serde_json::from_value::<ElicitResult>(answer))
                else {
                    return fail(
                        "The approval expired or was not for this draft. Nothing was posted.",
                    );
                };
                return self.settle(&social, player, p, &answer).await;
            }
            let form = ctx
                .client_capabilities()
                .and_then(|c| c.elicitation)
                .is_some_and(|e| e.form.is_some() || e.url.is_none());
            if self
                .seat_in(&ctx, &mandate_types::MatchId::new(&a.match_id))
                .await
                .is_err()
            {
                return fail("You can only invite friends to a match your player is in.");
            }
            if !form {
                return say(format!(
                    "This client can't show your player an approval form. Give them this link: they sign in, see the exact post and approve or decline it there. Nothing is posted otherwise.\n{}",
                    share_page(&a.match_id, &a.platform, &a.line)
                ));
            }
            let (pl, m, plat, line) = (
                player.clone(),
                a.match_id.clone(),
                a.platform.clone(),
                a.line.clone(),
            );
            let draft = match on(&social, move |s| {
                s.draft_share(&pl, &m, &m, &plat, INTRO, &line)
            })
            .await
            {
                Ok(d) => d,
                Err(e) => return fail(format!("No draft: {e}")),
            };
            let p = Pending {
                platform: a.platform,
                text: draft.text,
                invite_link: draft.invite_link,
            };
            if crate::feedback::mrtr(ctx.protocol_version().as_ref()) {
                let sealed = seal(&self.share_codec, &player, &p);
                return InputRequiredResult::new(Some(input_requests(&p)), Some(sealed)).into();
            }
            match ctx
                .peer
                .create_elicitation_with_timeout(approval_request(&p), Some(APPROVAL_TTL))
                .await
            {
                Ok(answer) => self.settle(&social, player, p, &answer).await,
                Err(_) => fail("Your player didn't answer, so nothing was posted."),
            }
        }
    }
}
