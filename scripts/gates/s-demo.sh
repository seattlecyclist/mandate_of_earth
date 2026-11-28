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
             # Fresh = recorded at (or after) the PR's last code change. Transcripts carry '# branch X @ <sha>';
             # no files outside docs/demos may differ between <sha> and the PR head. Clock-free and rebase-aware.
             sha=$(grep -Eom1 '@ [0-9a-f]{7,40}' "$d" | cut -c3- || true)
             headref=${PR_HEAD_SHA:-HEAD}
             if [ -n "$sha" ]; then
               git cat-file -e "$sha^{commit}" 2>/dev/null || { echo "FAIL: $d was recorded at $sha, which is not in this branch (rebased?); re-run scripts/demo.sh"; exit 1; }
               # Only files the PR itself changes count; files that arrived by merging main do not.
               mine=$(git diff --name-only "$(git merge-base "$BASE" "$headref" 2>/dev/null || echo "$BASE")" "$headref" -- . ':!docs/demos')
               later=$(comm -12 <(echo "$mine" | sort) <(git diff --name-only "$sha" "$headref" -- . ':!docs/demos' | sort) | head -5)
               [ -z "$later" ] || { echo "FAIL: $d is stale: these changed after it was recorded at $sha:"; echo "$later"; echo "re-record with scripts/demo.sh"; exit 1; }
             fi
             echo "in-repo demo ok: $d" ;;
  docs/*) echo "FAIL: only docs/demos/ files count as in-repo demos"; exit 1 ;;
  *) echo "FAIL: demo must be an https link or docs/demos/<file>, got '$d'"; exit 1 ;;
esac
