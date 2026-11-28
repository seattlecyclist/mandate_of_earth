# Contributing

The repo is public. **Never commit secrets**: keys live in OpenBao and on the server. CI only gets test keys.

## Loop (all mechanics are scripts; spend tokens on the work, not on git)
1. Claim an issue: assign yourself and add `in-progress`.
2. Branch from `main`, edit only your workstream's folders (`.github/OWNERSHIP.md`). No drive-by refactors: change only what the PR's purpose needs.
3. Inner loop: `scripts/test.sh -p <crate>` (one crate, seconds). Before pushing: `scripts/test.sh` (fmt, clippy, affected tests).
4. `scripts/verify.sh` runs every deterministic gate exactly as CI does (ownership, size <= 400 lines, no unsafe, scope, deny, secrets, fmt, clippy, tests) and prints one table; failures show only the failing tail.
5. `scripts/pr.sh -t "X: title" -c <issue> [-d <demo>]` (`-c` writes `Closes #n`; use `-p <issue>` for `Part of #n` on long-running workstream issues) rebases on main, verifies, opens or updates the PR from the template, assigns it and turns on squash auto-merge. `just pr`, `just verify`, `just test`, `just sync` are the same scripts.
6. Every PR needs a **Demo** line. Back-end and CLI: `scripts/demo.sh -n name "cmd" ...` records real commands to `docs/demos/name.txt` and `.html` (pr.sh does this for you). A UI or a demo worth a video: `/annotated-demo-video`, or `scripts/demo.sh --video spec.json out/` for terminal output as an annotated MP4. Edit the PR body and the demo check re-runs by itself.
7. Auto-merge lands the PR when CI is green. No approval wait. When `main` moves run `scripts/sync.sh`. Fix failing checks yourself. Never skip or weaken determinism or security tests.

## Shared contracts
`crates/types` holds everything that crosses crates, plus mocks of each service trait. Changes are additive, small, and merged fast.

## Tools
`rustup` (toolchain is pinned), `just`, `cargo-nextest`, `gitleaks`.
