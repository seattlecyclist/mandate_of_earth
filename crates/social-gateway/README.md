# social-gateway

Workstream I. The rule: an agent can draft a post but never send one. Only a human approving the exact text yields a single-use token (15 minutes, bound to player, platform and the SHA-256 of the text), and posting needs it.

| Module | Job |
|---|---|
| `approval` | issue and spend approval tokens |
| `draft` | compose and validate posts: only the invite link, no mentions, length and content filter |
| `policy` | one ask per match, three per week, pause after two rejections, opt-outs |
| `share` | share links for X, Bluesky, Threads, LinkedIn, Reddit, Facebook, WhatsApp, and copy text for Discord |
| `invite` | signed invite links that seat a friend, falling back to the inviter's next room |
| `card` | deterministic, markup-safe share card SVG |
| `platform` | `Gateway` implements `SocialPoster` over a `PlatformClient` per network and OAuth tokens from the PII vault |
| `service` | `SocialService`: `draft_share`, `approve_share`, `reject_share`, `post_share` for the gateways |

Real platform clients are not here yet: they need developer apps (below). Everything runs against `MockPlatform`.

## What the owner must register

Callback URL for each: `https://mandateofearth.com/oauth/<platform>/callback`. Client secrets go in OpenBao, never git. Apply in week 1; reviews can take weeks.

- **X**: developer app with OAuth 2.0 (PKCE); scopes `tweet.write`, `users.read`, `offline.access`. Posting needs a paid API tier, a separate budget line.
- **Bluesky**: no approval. Host an AT Protocol OAuth client metadata file at an https URL; scope `atproto transition:generic`.
- **LinkedIn**: developer app with the "Share on LinkedIn" product; scope `w_member_social`.
- **Threads**: Meta developer app with the Threads API; scopes `threads_basic`, `threads_content_publish`; app review.
- **Signing key**: a 32-byte random invite key in OpenBao.
