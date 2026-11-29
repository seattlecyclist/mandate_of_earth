#!/usr/bin/env bash
# Guard: the committed browser engine (web/site/engine) must equal a fresh build, and the recorded replays must still verify on it.
# Skips when no engine or site-engine file changed (BASE=origin/main, as the other PR scripts). Fix with: web/site/tools/publish.sh engine
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd); cd "$root"
if [ -n "${BASE:-}" ] && git rev-parse -q --verify "$BASE" >/dev/null &&
   git diff --quiet "$(git merge-base "$BASE" HEAD)" HEAD -- crates/engine crates/engine-wasm web/site/engine web/site/replays Cargo.lock; then
  echo "engine and site engine untouched: skipping"; exit 0
fi
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
crates/engine-wasm/build.sh "$tmp" >/dev/null
cmp -s "$tmp/mandate-engine.js" web/site/engine/mandate-engine.js || { echo "web/site/engine/mandate-engine.js is stale: run web/site/tools/publish.sh engine and commit it" >&2; exit 1; }
if cmp -s "$tmp/mandate_engine.wasm" web/site/engine/mandate_engine.wasm; then echo "committed engine is byte-identical to a fresh build"
else # other machines may link slightly different bytes: what matters is that both play identical matches
  node web/site/tools/compare-engines.mjs "$tmp/mandate_engine.wasm" web/site/engine/mandate_engine.wasm || { echo "web/site/engine/mandate_engine.wasm is stale: run web/site/tools/publish.sh engine and commit it" >&2; exit 1; }
fi
node web/site/tools/verify-replays.mjs
