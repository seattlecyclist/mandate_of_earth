# Ownership

Each folder is edited by one workstream's thread only. Need something in another folder? Open an issue with that `ws:` label, or make a small additive PR to `crates/types`. Shared files (workspace `Cargo.toml`, CI, `justfile`) change only through small separate PRs.

| ID | Label | Owns | Model |
|----|-------|------|-------|
| W0 | `ws:foundation` | `Cargo.toml`, `crates/types`, `xtask/`, `.github/`, `justfile`, `.gitleaks.toml`, `docs/CONTRIBUTING.md` | Sonnet 5.5 |
| A | `ws:engine` | `crates/engine` | Opus 5.5 |
| B | `ws:adapter` | `crates/adapter`, `data/fixtures` | Sonnet 5.5 |
| C | `ws:agents` | `crates/agents` | Opus 5.5 |
| D | `ws:house-proxy` | `crates/house-proxy` | Sonnet 5.5 |
| E | `ws:match-server` | `crates/match-server` | Opus 5.5 |
| F | `ws:mcp-gateway` | `crates/mcp-gateway` | Opus 5.5 |
| G | `ws:api-gateway` | `crates/api-gateway` | Sonnet 5.5 |
| H | `ws:pii-vault` | `crates/pii-vault`, `deploy/openbao` | Opus 5.5 |
| I | `ws:social` | `crates/social-gateway` | Sonnet 5.5 |
| J | `ws:site` | `web/site` | Sonnet 5.5 |
| K | `ws:mcp-apps` | `web/mcp-apps` | Sonnet 5.5 |
| L | `ws:wasm` | `crates/engine-wasm`, `web/earthciv-plugin` | Sonnet 5.5 |
| M | `ws:deploy` | `deploy/` (except `deploy/openbao`) | Sonnet 5.5 |
| N | `ws:security` | `fuzz/`, `docs/threat-model.md`, `deny.toml`, `scripts/security/`, `SECURITY.md` | Opus 5.5 |
| O | `ws:cli` | `crates/cli`, `balance/` | Sonnet 5.5 (Haiku 5.5 for bulk sim runs) |
| P | `ws:feedback` | `crates/feedback`, `triage/` | Sonnet 5.5 (Haiku 5.5 for labelling) |
| Q | `ws:seo` | `web/seo/`, `web/site/play/`, `web/site/guides/`, `web/site/agents/`, `web/site/seo/`, `web/site/.well-known/`, `web/site/llms.txt`, `web/site/llms-full.txt`, `web/site/robots.txt`, `web/site/sitemap.xml`, `web/site/js/analytics.js` | Sonnet 5.5 |
| R | `ws:evals` | `crates/evals`, `evals/` | Sonnet 5.5 (Opus 5.5 for eval design) |
