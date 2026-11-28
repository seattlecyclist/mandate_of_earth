#!/usr/bin/env bash
# Demo freshness: files that arrive by merging main must not make a transcript stale; the PR's own later edits must.
set -euo pipefail
R=$(git rev-parse --show-toplevel); W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
git clone -q --no-hardlinks "$R" "$W/wt" 2>/dev/null; cd "$W/wt"; git checkout -q --detach
g() { git -c user.email=t@t -c user.name=t "$@"; }
g checkout -q -b main-sim; echo a > main-a.txt; g add -A; g commit -qm main1            # "main" at M1
g checkout -q -b pr; echo p > pr-code.txt; g add -A; g commit -qm prcode
sha=$(git rev-parse --short HEAD); mkdir -p docs/demos; printf '# Demo\n# branch pr @ %s\n' "$sha" > docs/demos/d.txt; g add -A; g commit -qm demo
g checkout -q main-sim; echo b > main-b.txt; g add -A; g commit -qm main2; g checkout -q pr; g merge -q --no-edit main-sim   # main moved, merged in
printf 'Demo: docs/demos/d.txt\n' > "$W/body.md"
BASE=main-sim PR_BODY_FILE="$W/body.md" OFFLINE=1 "$R/scripts/gates/s-demo.sh" >/dev/null || { echo "FAIL: merging main made the demo stale"; exit 1; }
echo more >> pr-code.txt; g commit -qam prcode2
if BASE=main-sim PR_BODY_FILE="$W/body.md" OFFLINE=1 "$R/scripts/gates/s-demo.sh" >/dev/null 2>&1; then echo "FAIL: own later change not detected"; exit 1; fi
echo "demo freshness ok"
