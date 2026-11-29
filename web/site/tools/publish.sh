#!/usr/bin/env bash
# Publish what the EarthCiv Play extension and the board fetch from this site (issue #12):
#   maps/<edition>.json           {map, meta} bundle per edition, from data/maps (committed; rerun after the adapter changes)
#   engine/mandate_engine.wasm    the browser engine (built, not committed) and its JS loader
# Usage: web/site/tools/publish.sh [maps|engine|all]    (default all). Run `all` before building the site image.
# Both paths must be served with `Access-Control-Allow-Origin: *` (EarthCiv is another origin): see deploy/kamal/site/default.conf.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd); site=$root/web/site; what=${1:-all}
if [ "$what" = maps ] || [ "$what" = all ]; then
  for m in "$root"/data/maps/*.json; do
    case $m in *.meta.json) continue ;; esac
    ed=$(basename "$m" .json)
    [ -f "$root/data/maps/$ed.meta.json" ] || continue
    python3 -I - "$m" "$root/data/maps/$ed.meta.json" > "$site/maps/$ed.json" <<'PY'
import json, sys
print(json.dumps({"map": json.load(open(sys.argv[1])), "meta": json.load(open(sys.argv[2]))}, separators=(",", ":")))
PY
    echo "maps/$ed.json $(wc -c < "$site/maps/$ed.json") bytes"
  done
fi
if [ "$what" = engine ] || [ "$what" = all ]; then
  "$root/crates/engine-wasm/build.sh" "$site/engine" >/dev/null
  echo "engine/mandate_engine.wasm $(wc -c < "$site/engine/mandate_engine.wasm") bytes"
fi
