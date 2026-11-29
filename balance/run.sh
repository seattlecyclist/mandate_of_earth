#!/usr/bin/env bash
# Regenerate the balance report: balance/run.sh [matches] [extra moe balance args...]
# Scripted seats only, so it costs no model tokens. Real maps: MAPS=data/maps/us.json,data/maps/brazil.json balance/run.sh 1000
set -euo pipefail
cd "$(dirname "$0")/.."
n=${1:-3000}; shift || true
cargo run -q --release -p mandate-cli --bin moe -- balance --matches "$n" \
  --maps "${MAPS:-grid:10x8:7,grid:20x15:3,grid:6x5:11}" "$@"
