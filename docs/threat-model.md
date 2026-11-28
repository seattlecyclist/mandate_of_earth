# Threat model

Owner: workstream N (`ws:security`). Source: the security section of the design spec. We assume success brings constant attack, so every control should be enforced by a check, not by convention.

Each threat lists the controls and **the check that proves the control is in place**. Status is one of **enforced** (a check runs today), **pending** (the check is planned and waits for the crate that implements the control), or **manual** (needs a person: a review, a pen test or an ops runbook).

Security tests are written so they don't hand attackers a recipe. They assert the control holds, not how to break a deployed instance.

## Gates on every PR

| Gate | Where | Status |
|---|---|---|
| No unsafe Rust: workspace `unsafe_code = "forbid"`, every crate opts into workspace lints, nothing relaxes it. At most one reviewed exception, listed in `scripts/security/unsafe-allowlist.txt` | `scripts/security/unsafe-gate.sh`, CI job `security` | enforced |
| Dependency advisories (RustSec, the cargo-audit database), yanked crates, permissive licenses only, no OpenSSL, crates.io only | `deny.toml`, `cargo deny --locked check`, CI job `security` | enforced |
| Secret scanning before commit and in CI | `.githooks/pre-commit`, CI job `gitleaks` | enforced |
| Fuzz smoke test: seeded inputs and the saved corpus for every target, on stable, under a second | `fuzz/tests/smoke.rs` in `just check` | enforced |
| Clippy with warnings as errors, rustfmt | `just check` | enforced |
| Determinism property tests for the engine | `crates/engine` (A) | pending |
| GitHub push protection and branch protection | repo settings (admin) | manual |

Nightly, outside the PR path: `cargo-fuzz` on every target for 15 minutes each (`.github/workflows/fuzz-nightly.yml`). A crash opens a `ws:security` issue, and its input is added to `fuzz/corpus/<target>/` with the fix. Launch goal from the spec: 24 hours of fuzzing with no crashes.

## Threats

| Threat | Controls | Check | Status |
|---|---|---|---|
| **Personal data theft**: dump the user table for emails | AES-256-GCM per-record data keys wrapped by an OpenBao transit key. HMAC blind index with a separate key. A separate PII database only `pii-vault` reaches. Crypto-shredding on delete | `pii-vault` tests: the stored row contains no plaintext, no key, and no stable ciphertext for the same email. A deleted user's data cannot be decrypted. A test asserts that no crate except `pii-vault` depends on the PII database driver | pending (H) |
| **Account takeover** | No passwords: OAuth or passkey only. Short-lived access tokens, rotating refresh tokens revoked on reuse. MCP OAuth 2.1 with PKCE and audience-bound tokens | `api-gateway` and `mcp-gateway` tests: refresh reuse revokes the family, a token for another audience is refused, a missing PKCE verifier is refused. Fuzz target for the token parser | pending (G, F) |
| **Cheating the leaderboard** | Server-authoritative outcomes. Ed25519-signed logs replayed for verification. Seat inputs accepted only inside the moment window | Engine determinism property test (same seed and inputs give the same hash, native and WASM). Log verifier rejects any altered byte. Fuzz target for log parsing. A match-server test rejects an answer outside the window or from the wrong seat | pending (A, E, L) |
| **Bot farms** | Verified email and account age for rated play. Limits per account, device, IP and ASN. Unrated pool for new accounts | `api-gateway` tests for each limit. Bot defence at the edge | pending (G, M) |
| **Draining the house fund** | Model key only in `house-proxy`. Per-bucket ledger, daily cap, starter limits, anomaly alerts, kill switch | `house-proxy` tests: a call over the cap is refused, the kill switch moves every seat to scripted personas. A gitleaks rule and a dependency check ensure no other crate reads the model key | pending (D) |
| **Prompt injection** through statements and offer terms | 280-character cap, screening, an untrusted-text field fenced in prompts and tool output, and no tool that acts outside the game | `offer_json` fuzz target (enforced). `agents` tests: untrusted text can't close its fence, and fenced output survives any input. Fuzz target for the prompt builder | partial (C) |
| **Webhook SSRF** | https only, a verification handshake, a private-range deny-list checked at delivery time, no redirects, signed deliveries | `mcp-gateway` tests over a table of private, loopback, link-local, IPv6-mapped and DNS-rebinding addresses. Fuzz target for the URL validator | pending (F) |
| **XSS in views** | Text only ever inserted as text. Strict CSP with no remote origins. Allowed character set for civilization names | `web/*` tests that render hostile names. A CSP header test. Fuzz target for the name validator | pending (J, K) |
| **DDoS** | CDN and WAF, per-route rate limits, SSE caps, bounded queues | Load test in staging. `api-gateway` test that overload is shed with 429/503, not unbounded memory. `MAX_INPUT` bound in parsers | pending (G, M) |
| **Supply chain** | Minimal dependencies, pinned lockfile, cargo-deny and cargo-audit, cargo-vet, reproducible and signed builds, an SBOM per release | `cargo deny --locked check` (enforced). cargo-vet and release signing come with the deploy workstream | partial (M) |
| **Insider or credential leak** | Least privilege, a secrets manager, rotation, separate production accounts, append-only audit logs | gitleaks (enforced). Placeholder-only `.env.example`. Deploy runbook | partial (M) |
| **Over-collection** | Email is the only personal data. Logs never contain emails or tokens | Test that log output for a full sign-in flow contains no email or token (G, H) | pending |

## Fuzz targets

| Target | Input | Status |
|---|---|---|
| `moment_json`, `offer_json`, `event_json`, `match_state_json` | Shared contracts as JSON from agents, gateways, logs and storage. Whatever parses must re-encode to the same value | enforced |
| `structured_roundtrip` | Well-formed shared values built from fuzz bytes | enforced |
| charter / directive parser | Player-written persona charter | pending (C) |
| moment answer schema | Agent answers to moments | pending (C) |
| signed match log | Replay files and uploaded logs. Unsigned replay is covered by `engine_session`, signatures by E | partial (E) |
| `adapter_edition` | usaciv-family map data (#36 open) | enforced |
| `engine_session` | Engine inputs (map, charters, policies, moment inputs, offers, steps) and log replay, through the browser JSON API | enforced |
| MCP requests | JSON-RPC from MCP clients | pending (F) |

To add one: write a `fn(&[u8])` in `fuzz/src/targets.rs`, register it in `TARGETS`, add `fuzz/libfuzzer/fuzz_targets/<name>.rs` with its `[[bin]]`, seed `fuzz/corpus/<name>/`, and add it to the nightly matrix. The smoke test fails if a registered target has no cargo-fuzz binary.

## Red-team checklist (before public launch)

- [ ] Every row above is **enforced** or has a signed-off manual check
- [ ] 24 hours of fuzzing with no crashes on every target
- [ ] External penetration test, with findings fixed or accepted in writing
- [ ] Rotate every production secret once, end to end, from the runbook
- [ ] Restore a backup to a clean host and verify it
- [ ] Try to reach the PII database from every service except `pii-vault`
- [ ] Try to spend house-fund tokens from an unverified account
- [ ] Send a hostile statement and offer to a Claude desktop seat and confirm it stays fenced
- [ ] Register private, loopback and rebinding webhook URLs
- [ ] Incident runbook with a 1-hour first response, a status page, and a bug bounty ready for after launch
