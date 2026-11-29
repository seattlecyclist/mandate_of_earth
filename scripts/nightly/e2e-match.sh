#!/usr/bin/env bash
# Nightly end-to-end match: sign in, connect an agent over OAuth and play a full
# match through /mcp on Postgres, OpenBao and pii-vault (crates/server/e2e).
set -euo pipefail
exec "$(dirname "$0")/../../crates/server/e2e/run.sh"
