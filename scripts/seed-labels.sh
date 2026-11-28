#!/usr/bin/env bash
# Create ws: labels. Needs gh authenticated with repo scope: scripts/seed-labels.sh seattlecyclist/mandate_of_earth
set -euo pipefail
repo=${1:?owner/repo}
for l in foundation engine adapter agents house-proxy match-server mcp-gateway api-gateway pii-vault social site mcp-apps wasm deploy security cli; do
  gh label create "ws:$l" --repo "$repo" --color 1f6feb --force
done
gh label create in-progress --repo "$repo" --color fbca04 --force
