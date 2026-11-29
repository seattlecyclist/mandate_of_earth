#!/usr/bin/env bash
# Run a web package's tests, but only when it (or this script) changed against main, so PRs that do not
# touch it stay fast. Always exits 0 when nothing changed. Usage: scripts/web-test.sh [dir]   (default web/mcp-apps)
source "$(dirname "$0")/lib.sh"
dir=${1:-web/mcp-apps}
[ -f "$dir/package.json" ] || { echo "$dir has no package.json yet: nothing to test"; exit 0; }
if [ "${FORCE:-0}" != 1 ] && ! changed_files | grep -qE "^($dir/|scripts/web-test.sh$)"; then echo "$dir unchanged: skipped"; exit 0; fi
cd "$dir"
if [ -f package-lock.json ]; then npm ci --no-audit --no-fund; else npm install --no-audit --no-fund; fi
npm test --if-present
