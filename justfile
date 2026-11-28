# Fast local checks. `just check` only tests crates changed since main (plus their dependents).
set shell := ["bash", "-euo", "pipefail", "-c"]

base := env_var_or_default("BASE", "origin/main")

default:
    @just --list

# Format check, clippy and nextest on affected crates only. Aim: under a minute.
check:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo fmt --all -- --check
    crates=$(cargo xtask affected {{base}})
    if [ -z "$crates" ]; then echo "no affected crates"; exit 0; fi
    echo "affected: $(echo $crates | tr '\n' ' ')"
    pk=""; for c in $crates; do pk="$pk -p $c"; done
    cargo clippy $pk --all-targets -- -D warnings
    if command -v cargo-nextest >/dev/null; then cargo nextest run $pk --no-tests=pass; else cargo test $pk; fi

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
