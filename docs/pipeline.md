# PR pipeline

Mechanics are scripts, so agents spend tokens on the work. Same commands locally and in CI.

| Command | What it does |
|---|---|
| `scripts/test.sh [-p crate] [--all]` | fmt, clippy, tests on affected crates; `-p` is the seconds-long inner loop |
| `scripts/verify.sh [--static\|--rust] [--skip a,b]` | every gate, one table, `target/verify/report.json` |
| `scripts/sync.sh` | rebase on main, auto-resolves `Cargo.lock` |
| `scripts/demo.sh -n name 'cmd'...` | record real commands to `docs/demos/name.{txt,html}` (`--video` for an annotated MP4) |
| `scripts/pr.sh -t "X: title" -c N` | sync, verify, demo, push, open or update PR, assign, auto-merge |

## Layer 1: deterministic gates (blocking, minutes)
fmt, clippy `-D warnings`, affected-crate tests, web/mcp-apps tests (`web-apps` job, skips when untouched), no new `unsafe`, cargo-deny (security job), gitleaks, ownership (one workstream per PR), size (400 lines), scope (no format-only churn), golden files (re-recording needs `Golden-update:`), paused workstreams, demo (link resolves or transcript recorded at the PR's last code change). PR-body checks re-run when the body is edited. The single required check is `gate` (`.github/workflows/gate.yml`): add a gate by listing its job in `REQUIRED`.
Overrides live in the PR body: `Size-override:`, `Cross-workstream:`, `Golden-update:`.

## Layer 2: independent AI review (`scripts/ai-review`)
A different model from the author (author trailer decides) reviews the diff with the gate results. Only correctness, security, data loss, rule-breaking and unrelated behaviour changes; each finding needs a line that the PR added and a concrete failing scenario or it is dropped by script. Only high or critical blocks. Sensitive folders get a second, security-only pass. Hard stop: one review, one re-check of those findings (fixes plus `Review-response: <id>: <why>` lines), then no more model calls; unresolved items escalate to a human, who clears them with the `review-override` label. Medium and low become `review-followup` issues and are never raised on the PR. Needs the `ANTHROPIC_API_KEY` repo secret; without it the job passes as skipped.

## Layer 3: nightly (`.github/workflows/nightly.yml`)
Full workspace tests, long fuzzing, mutation testing of the engine (70% caught), coverage vs `.github/coverage-baseline.txt` (bump by hand), end-to-end match. A failure opens a `nightly-failure` issue labelled with the owning workstreams; their PRs are blocked until it closes, except the PR that says `Closes #issue`. The next green night closes it.
