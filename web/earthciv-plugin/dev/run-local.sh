#!/usr/bin/env bash
# Run the Play extension against a local copy of EarthCiv. Nothing is sent anywhere.
#   web/earthciv-plugin/dev/run-local.sh [--no-serve]      env: EARTHCIV=<path to a clone of earthciv/earthciv> PORT=8765 EDITION=us
# Builds the engine for the browser, makes the game map for the edition with the adapter, copies EarthCiv's web/ to a
# work dir, drops the extension in (one new folder plus one line in web/js/ext/index.js) and serves it.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
ec=${EARTHCIV:-$root/target/earthciv}
port=${PORT:-8765}
edition=${EDITION:-us}
[ -d "$ec/web" ] || git clone --depth 1 https://github.com/earthciv/earthciv "$ec"
work=$root/target/earthciv-play
rm -rf "$work" && mkdir -p "$work"
cp -r "$ec/web/." "$work/"
# the extension
mkdir -p "$work/js/ext/mandate"
cp "$here"/../*.js "$work/js/ext/mandate/"
sed -i 's#const MODULES = \[#const MODULES = ["./mandate/index.js", #' "$work/js/ext/index.js"
# the engine and the map, served from the same origin
"$root/crates/engine-wasm/build.sh" "$work/engine" >/dev/null
mkdir -p "$work/maps"
cargo run -q --manifest-path "$root/Cargo.toml" -p mandate-adapter --bin adapt -- \
  "$ec/web/data/$edition" "$edition" "$ec/web/data/ports.json" ${SUPPLEMENT:+--supplement "$SUPPLEMENT"} > "$work/maps/$edition.json"
echo "ready: http://localhost:$port/?country=$edition&moe=http://localhost:$port#play=1"
[ "${1:-}" = --no-serve ] || exec python3 -m http.server "$port" --directory "$work"
