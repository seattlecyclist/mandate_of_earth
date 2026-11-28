#!/usr/bin/env bash
# Demo check: the PR body has `Demo: <https url | docs/demos/file>`; in-repo demos must exist and
# be at least as new as the PR's last code commit. Reads PR_BODY_FILE (CI fetches the live body).
source "$(dirname "$0")/../lib.sh"
[ -n "${PR_BODY_FILE:-}" ] || { echo "no PR body (local run before the PR exists): skipped"; exit 77; }
line=$(grep -Eim1 '^\s*\**demo\**:\s*\S' "$PR_BODY_FILE" || true)
[ -n "$line" ] || { echo "FAIL: PR body needs a line 'Demo: <link>' (see .github/pull_request_template.md)"; exit 1; }
d=$(echo "$line" | sed -E 's/^[^:]*:\**\s*//; s/^[<(\[]+//; s/[)>\]].*$//; s/\s.*$//')
case $d in
  https://*) code=$(curl -s -o /dev/null -L -m 15 -w '%{http_code}' "$d" || true)
             case $code in 2*|401|403) echo "demo link ok ($code)";; *) echo "FAIL: demo link $d returned $code"; exit 1;; esac ;;
  docs/demos/*) [ -f "$d" ] || { echo "FAIL: $d is not in the PR"; exit 1; }
             last=$(git log -1 --format=%ct "$(merge_base)"..HEAD -- . ':!docs/demos' ':!.github/pull_request_template.md' 2>/dev/null); last=${last:-0}
             # In a PR checkout every commit has the same checkout time, so compare git history only when it is meaningful.
             dc=$(git log -1 --format=%ct -- "$d" 2>/dev/null); dc=${dc:-0}
             if [ "$dc" -gt 0 ] && [ "$dc" -lt "$last" ] && [ "${DEMO_STALE_OK:-0}" != 1 ]; then
               echo "FAIL: $d is older than the last code commit; re-record with scripts/demo.sh"; exit 1; fi
             echo "in-repo demo ok: $d" ;;
  *) echo "FAIL: demo must be an https link or docs/demos/<file>, got '$d'"; exit 1 ;;
esac
