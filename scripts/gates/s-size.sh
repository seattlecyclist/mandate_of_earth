#!/usr/bin/env bash
# PRs stay reviewable and focused: <= 400 changed lines (excluding lockfile, demos, fixtures, generated).
# Override: "Size-override: <reason>" in the PR body, or the size-override label.
source "$(dirname "$0")/../lib.sh"
LIMIT=${SIZE_LIMIT:-400}
mb=$(merge_base)
n=$(git diff --numstat "$mb" -- . ':!Cargo.lock' ':!docs/demos' ':!data/fixtures' ':!*.snap' ':!*.golden' \
    | awk '{a+=$1; d+=$2} END {print a+d+0}')
u=$(git ls-files --others --exclude-standard -- . ':!docs/demos' ':!data/fixtures' | xargs -r cat 2>/dev/null | wc -l)
n=$((n+u))
echo "changed lines: $n (limit $LIMIT)"
[ "$n" -le "$LIMIT" ] && exit 0
body=$( [ -n "${PR_BODY_FILE:-}" ] && cat "$PR_BODY_FILE" || true)
if echo "$body" | grep -Eiq '^size-override:\s*\S' || echo "${PR_LABELS:-}" | grep -q size-override; then echo "override accepted"; exit 0; fi
echo "FAIL: PR too large. Split it, or add 'Size-override: <reason>' to the body."; exit 1
