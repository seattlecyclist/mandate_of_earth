# Contributing

The repo is public. **Never commit secrets**: keys live in OpenBao and on the server. CI only gets test keys.

## Loop
1. Claim an issue: assign yourself and add `in-progress`.
2. Branch from `main`, edit only your workstream's folders (`.github/OWNERSHIP.md`).
3. `just hooks` once, then `just check` before pushing (tests only affected crates, plus dependents).
4. Open a PR under ~400 lines. Fill the template, including the **Demo** link: `/annotated-demo-video` for UI, `/annotated-terminal-demo-video` for back-end and CLI. Link with `Closes #n`.
5. Squash auto-merge turns on when the PR opens; it merges when CI is green. No approval wait.
6. When `main` moves, rebase. On a `Cargo.lock` conflict take main's and run `cargo update -w`. Fix failing checks yourself. Never skip or weaken determinism or security tests.

## Shared contracts
`crates/types` holds everything that crosses crates, plus mocks of each service trait. Changes are additive, small, and merged fast.

## Tools
`rustup` (toolchain is pinned), `just`, `cargo-nextest`, `gitleaks`.
