#!/usr/bin/env bash
# Dependency audit + licences, from deny.toml (owned by ws:security).
source "$(dirname "$0")/../lib.sh"
[ -f deny.toml ] || { echo "deny.toml not present yet: skipped"; exit 77; }
have cargo-deny || { echo "cargo-deny not installed locally (CI runs it): skipped"; exit 77; }
cargo deny --offline check licenses bans sources 2>&1 | tail -20
if [ "${DENY_ADVISORIES:-1}" = 1 ]; then cargo deny check advisories 2>&1 | tail -20; fi
