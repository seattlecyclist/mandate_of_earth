#!/usr/bin/env bash
# Regenerate data/maps/<country>.json (+ .meta.json) for the countries beyond the US and Brazil,
# from pinned upstream commits of their EarthCiv community ports (all MIT). Needs network
# (raw.githubusercontent.com) and a Rust toolchain. Run from the repo root:
#   crates/adapter/tools/build_world_maps.sh [country ...]
#   BOARD_ONLY=1 crates/adapter/tools/build_world_maps.sh [country ...]   site board data only, maps untouched
# Each port's counties are grouped into finer regions by subdivide.py (see its header).
# Bump a SHA below to refresh that country; then regenerate its cuts (deploy/RUNBOOK.md).
set -euo pipefail
cd "$(dirname "$0")/../../.."

PORTS=2926d76008c2591e78291a2b4604798c5578aaf6  # earthciv/earthciv: ports.json (ids, licences, makers)
# Each country also gets the site board's files in web/site/board/data/<country>/.
# country | port id | map id | repo@sha | data dir | display name | subdivide.py options
# Brazil's map comes from build_maps.sh; only its board data is made here.
COUNTRIES=(
  "brazil|terra-a-vista|br|ciro-maciel/terra-a-vista@4978ee49511994a1a65320ac37a89a023b742474|web/data|Brazil|--units states --board-only"
  "canada|ca|ca|earthciv/earthciv@0dba6d6fa1d249a51fbb0ccefcfa5333c5c8cc97|web/data/ca|Canada|--target 50"
  "germany|deciv|de|wdenk/deciv@db449b0842b32c024f30932c20bf2cc57f5152bf|web/data|Germany|--target 70"
  "france|franceciv-pham|fr|arthurpham/franceciv@d401cc8ca9ae11f920a9cc6ba706fa8237bee521|web/data|France|--units counties --drop GUA,GUY,REU,MTQ,MAY,NCL,PYF,STB,SMT,SPM,WAF"
  "italy|italiaciv|it|MacroReds/italiaciv@70af4e08ee900a489f230e0e42d4b75115c9197a|web/data|Italy|--units cities"
  "poland|pol-civ|pl|jarektkaczyk/pol-civ@3367183fd827f6ad451558fb504819915b1c4043|web/data|Poland|--target 70"
  "turkey|turco-land|tr|MaiStudioCO/turco.land@61adc5556c83d489cbabc19303df55cfa39d72d3|web/data|Turkey|--units states"
  "thailand|thaiciv|th|anusornc/thaiciv@2d2325d01a63618adc7432022108146bb8108f54|web/data|Thailand|--units states"
  "peru|peruciv|pe|carlosbalarezo-spec/peruciv@0f3e7e752e247b4c3dcdb1915b0d6fe74424dcbd|web/data|Peru|--target 50"
)
FILES="world states nation cities counties sources disasters infrastructure resources wonders military trade"

tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
touch "$tmp/sources"
curl -fsSL --retry 3 -o "$tmp/ports.json" "https://raw.githubusercontent.com/earthciv/earthciv/$PORTS/web/data/ports.json"
cargo build -q -p mandate-adapter --bin adapt
adapt=target/debug/adapt
want=" $* "
for row in "${COUNTRIES[@]}"; do
  IFS='|' read -r country port mapid src dir name opts <<<"$row"
  board_only=${BOARD_ONLY:-}; [[ $opts == *--board-only* ]] && board_only=1; opts=${opts/--board-only/}
  [ $# -eq 0 ] || [[ $want == *" $country "* ]] || continue
  repo=${src%@*}; sha=${src#*@}
  ed="$tmp/$country/edition"; fine="$tmp/$country/fine"; mkdir -p "$ed"
  for f in $FILES; do # optional files may be missing; the adapter reads what is there
    curl -fsSL --retry 3 -o "$ed/$f.json" "https://raw.githubusercontent.com/$repo/$sha/$dir/$f.json" 2>/dev/null || rm -f -- "$ed/$f.json"
  done
  # shellcheck disable=SC2086 # options are words
  python3 -I crates/adapter/tools/subdivide.py "$ed" "$fine" $opts \
    --board "web/site/board/data/$country" --map-id "$mapid" --slug "$country" --title "$name"
  [ -z "$board_only" ] || continue
  python3 -I - "$tmp/ports.json" "$port" "$name" "$tmp/$country/ports.json" <<'PY'
import json, sys
src, port, name, out = sys.argv[1:5]  # the map is named after the country, not the port
d = json.load(open(src))
for p in d["ports"]:
    if p["id"] == port:
        p["name"] = name
json.dump(d, open(out, "w"))
PY
  $adapt "$fine" "$port" "$tmp/$country/ports.json" --out "data/maps/$country"
  echo "$country: $repo@$sha ($port), regions by subdivide.py $opts" >> "$tmp/sources"
done
# SOURCES.txt: the rebuilt countries' lines replaced, every other line kept.
grep -v -F -f <(cut -d: -f1 "$tmp/sources" | sed 's/$/:/') data/maps/SOURCES.txt > "$tmp/SOURCES.txt" || true
cat "$tmp/sources" >> "$tmp/SOURCES.txt"
cp "$tmp/SOURCES.txt" data/maps/SOURCES.txt
echo "next: regenerate cuts for the rebuilt maps (deploy/RUNBOOK.md, Starting cuts on the real maps)"
