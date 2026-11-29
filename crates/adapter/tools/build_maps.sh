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

# County tables for the US regions (public domain): ACS 5-year 2023, BEA county GDP, Census Gazetteer.
mkdir -p "$tmp/county"
for t in c24030 b01003 b19013 b23025 b25070; do # county rows only; the national files are large
  curl -fsSL --retry 3 "https://www2.census.gov/programs-surveys/acs/summary_file/2023/table-based-SF/data/5YRData/acsdt5y2023-$t.dat" \
    | awk -F'|' 'NR==1 || $1 ~ /^0500000US/' > "$tmp/county/acsdt5y2023-$t.dat"
done
curl -fsSL --retry 3 -o "$tmp/county/cagdp2.zip" https://apps.bea.gov/regional/zip/CAGDP2.zip
curl -fsSL --retry 3 -o "$tmp/county/gaz.zip" https://www2.census.gov/geo/docs/maps-data/data/gazetteer/2023_Gazetteer/2023_Gaz_counties_national.zip
(cd "$tmp/county" && unzip -q -o cagdp2.zip CAGDP2__ALL_AREAS_2001_2024.csv && unzip -q -o gaz.zip)
# States split into about 140 regions of whole counties (see the script's header).
python3 crates/adapter/tools/subdivide_us.py "$tmp/us" "$tmp/county" "$tmp/usfine" --supplement data/fixtures/supplements/us

cargo build -q -p mandate-adapter --bin adapt
adapt=target/debug/adapt
$adapt "$tmp/usfine" us "$tmp/ports.json" --supplement "$tmp/usfine/supplement" --out data/maps/us
# The site board draws the same hexes: its world file carries the regions as "states".
cp "$tmp/usfine/world.json" web/site/board/data/us/world.json
$adapt "$tmp/br" terra-a-vista "$tmp/ports.json" --out data/maps/brazil
printf 'us: earthciv/earthciv@%s\nbrazil: ciro-maciel/terra-a-vista@%s\nquakes: USGS ComCat via crates/adapter/tools/usgs_quakes.py\nus regions: ACS 5-year 2023 (C24030 B01003 B19013 B23025 B25070), BEA CAGDP2, Census 2023 Gazetteer, via crates/adapter/tools/subdivide_us.py\n' "$EARTHCIV" "$TERRA" > data/maps/SOURCES.txt
