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
for f in mandate_engine.wasm mandate-engine.js; do
  cmp -s "$tmp/$f" "web/site/engine/$f" || {
    echo "web/site/engine/$f is stale: run web/site/tools/publish.sh engine and commit it" >&2
    echo "fresh $(sha256sum < "$tmp/$f" | cut -c1-16) $(wc -c < "$tmp/$f") bytes; committed $(sha256sum < "web/site/engine/$f" | cut -c1-16) $(wc -c < "web/site/engine/$f") bytes" >&2
    off=$(cmp "$tmp/$f" "web/site/engine/$f" | sed -n 's/.*byte \([0-9]*\),.*/\1/p' || true); off=${off:-1}
    echo "env RUSTFLAGS=[${RUSTFLAGS:-}] ENCODED=[${CARGO_ENCODED_RUSTFLAGS:-}] HOME=$HOME CARGO_HOME=${CARGO_HOME:-} sysroot=$(rustc --print sysroot)" >&2; rustc -vV >&2
    echo "first difference at byte $off; fresh then committed:" >&2
    for g in "$tmp/$f" "web/site/engine/$f"; do tail -c +"$((off > 48 ? off - 48 : 1))" "$g" | head -c 112 | od -An -tx1 -v | tr -d '\n' >&2; echo >&2; done
    exit 1; }
done
echo "committed engine matches a fresh build"
node web/site/tools/verify-replays.mjs
