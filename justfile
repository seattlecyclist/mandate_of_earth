# Fast local checks. `just check` only tests crates changed since main (plus their dependents).
set shell := ["bash", "-euo", "pipefail", "-c"]

base := env_var_or_default("BASE", "origin/main")

default:
    @just --list

# Format check, clippy and nextest on affected crates only. Aim: under a minute.
check:
    scripts/test.sh

# Tests. `just test`: affected crates. `just test -p engine`: one crate, tests only. `just test --all`.
test *ARGS:
    scripts/test.sh {{ARGS}}

# Every deterministic gate, exactly as CI runs them. Writes target/verify/report.json.
verify *ARGS:
    scripts/verify.sh {{ARGS}}

# Tests for web/mcp-apps (skips when unchanged; FORCE=1 to always run).
web:
    scripts/web-test.sh web/mcp-apps

# Rebase on main (Cargo.lock conflicts auto-resolved).
sync:
    scripts/sync.sh

# Verify, push and open (or update) an auto-merging PR. `just pr -t "B: title" -c 12 -d <demo>`
pr *ARGS:
    scripts/pr.sh {{ARGS}}

# Everything: whole workspace. CI runs this on every merge to main.
check-all:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    if command -v cargo-nextest >/dev/null; then cargo nextest run --workspace --no-tests=pass; else cargo test --workspace; fi

# Security gates: no unsafe Rust, then cargo-deny (advisories, licenses, bans, sources).
security:
    scripts/security/unsafe-gate.sh
    cargo deny --locked check

# Long fuzz run on one target (nightly toolchain). Example: just fuzz moment_json 300
fuzz target secs="60":
    mkdir -p fuzz/libfuzzer/corpus/{{target}}
    cargo +nightly fuzz run --fuzz-dir fuzz/libfuzzer {{target}} fuzz/libfuzzer/corpus/{{target}} fuzz/corpus/{{target}} -- -max_total_time={{secs}}

# Scan the working tree and history for secrets.
secrets:
    gitleaks detect --config .gitleaks.toml --redact -v

# Install the gitleaks pre-commit hook.
hooks:
    git config core.hooksPath .githooks
