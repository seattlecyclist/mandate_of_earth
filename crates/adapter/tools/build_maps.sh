#!/usr/bin/env bash
# Regenerate data/maps/{us,brazil}.json (+ .meta.json) from pinned upstream commits.
# Needs network (raw.githubusercontent.com) and a Rust toolchain. Run from the repo root:
#   crates/adapter/tools/build_maps.sh
# Bump the SHAs below to refresh the data; the maps' attribution and licence come from the sources.
set -euo pipefail
cd "$(dirname "$0")/../../.."

EARTHCIV=0dba6d6fa1d249a51fbb0ccefcfa5333c5c8cc97       # github.com/earthciv/earthciv (MIT)
TERRA=4978ee49511994a1a65320ac37a89a023b742474          # github.com/ciro-maciel/terra-a-vista (MIT)
raw() { echo "https://raw.githubusercontent.com/$1/$2/$3"; }

tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/us" "$tmp/br" data/maps

fetch() { # dir repo sha path... (files saved by basename)
  local dir=$1 repo=$2 sha=$3; shift 3
  for f in "$@"; do curl -fsSL --retry 3 -o "$dir/$(basename "$f")" "$(raw "$repo" "$sha" "$f")"; done
}
fetch "$tmp" earthciv/earthciv "$EARTHCIV" web/data/ports.json
fetch "$tmp/us" earthciv/earthciv "$EARTHCIV" $(for f in world states nation cities sources disasters infrastructure resources wonders military trade; do echo web/data/us/$f.json; done)
fetch "$tmp/br" ciro-maciel/terra-a-vista "$TERRA" $(for f in world states nation cities sources series_disasters infrastructure resources wonders trade; do echo web/data/$f.json; done)

cargo build -q -p mandate-adapter --bin adapt
adapt=target/debug/adapt
$adapt "$tmp/us" us "$tmp/ports.json" --supplement data/fixtures/supplements/us --out data/maps/us
$adapt "$tmp/br" terra-a-vista "$tmp/ports.json" --out data/maps/brazil
printf 'us: earthciv/earthciv@%s\nbrazil: ciro-maciel/terra-a-vista@%s\nquakes: USGS ComCat via crates/adapter/tools/usgs_quakes.py\n' "$EARTHCIV" "$TERRA" > data/maps/SOURCES.txt
