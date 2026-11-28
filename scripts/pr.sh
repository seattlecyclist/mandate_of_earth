#!/usr/bin/env bash
# One command from finished work to an auto-merging PR. No AI tokens needed.
#   scripts/pr.sh -t "B: adapter loads maps" [-c 12 | -p 12] [-d <demo url|docs/demos/x.txt>] [-s <size override reason>] [--draft] [--no-verify]
# Steps: commit leftovers -> rebase on main (Cargo.lock auto-resolved) -> verify gates -> demo ->
#        push -> open (or update) PR from the template -> assignee -> auto-merge.
# PR_BODY_PREFIX=<file> prepends a file (e.g. attribution lines) to the body.
source "$(dirname "$0")/lib.sh"
title=""; closes=""; part=""; demo=""; draft=false; verify=1; sizeov=""
while [ $# -gt 0 ]; do case $1 in
  -t) title=$2; shift ;; -c) closes=$2; shift ;; -p) part=$2; shift ;; -d) demo=$2; shift ;; -s) sizeov=$2; shift ;;
  --draft) draft=true ;; --no-verify) verify=0 ;; *) die "unknown arg $1" ;;
esac; shift; done
branch=$(git rev-parse --abbrev-ref HEAD); [ "$branch" != main ] || die "on main; create a branch first"
slug=$(repo_slug); owner=${slug%/*}
if [ -n "$(git status --porcelain)" ]; then
  [ -n "$title" ] || die "uncommitted changes: pass -t to commit them"
  git add -A && git commit -q -m "$title" && say "committed leftovers"
fi
scripts/sync.sh
[ -n "$title" ] || title=$(git log -1 --format=%s)
# Demo: use -d, else a transcript committed on this branch, else record one now.
if [ -z "$demo" ]; then
  demo=$(git diff --name-only "$(merge_base)" -- docs/demos | head -1)
  if [ -z "$demo" ] && [ -x scripts/demo.sh ]; then demo=$(scripts/demo.sh --auto) && git add -A docs/demos && git commit -q -m "Add demo transcript" ; fi
  [ -n "$demo" ] || die "no demo: pass -d <link|docs/demos/file> (see scripts/demo.sh)"
fi
# Body from the template, filled deterministically. Keep attribution lines an existing PR already has.
body=$OUT/pr-body.md
n=$(gh api "repos/$slug/pulls?head=$owner:$branch&state=open" --jq '.[0].number // empty' 2>/dev/null || true)
if [ -n "$n" ] && [ -z "${PR_BODY_PREFIX:-}" ]; then
  gh api "repos/$slug/pulls/$n" --jq '.body // ""' | awk '/^<!-- claude-projects-attribution/ {p=1} p && NR<=2 {print}' > "$OUT/prefix.md"
  [ -s "$OUT/prefix.md" ] && export PR_BODY_PREFIX=$OUT/prefix.md
fi
{ [ -n "${PR_BODY_PREFIX:-}" ] && cat "$PR_BODY_PREFIX" && echo
  echo "## What changed"; git log --reverse --format='- %s' "$BASE"..HEAD
  echo; git diff --stat "$BASE"...HEAD | tail -1
  echo; echo "## How it was tested"; echo '`scripts/verify.sh` (same gates as CI):'; echo '```'; echo '__VERIFY__'; echo '```'
  echo; echo "## Demo (required)"; echo "Demo: $demo"
  echo; echo "${closes:+Closes #$closes}${part:+Part of #$part}"; [ -n "$sizeov" ] && echo && echo "Size-override: $sizeov"; true; } > "$body"
if [ $verify = 1 ]; then
  scripts/verify.sh --skip demo --body "$body" | tee "$OUT/verify.out" | tail -20 || die "gates failed; fix and re-run scripts/pr.sh"
  [ "${PIPESTATUS[0]}" = 0 ] || die "gates failed; fix and re-run scripts/pr.sh"
  summary=$(sed -n '/^GATE/,/^total/p' "$OUT/verify.out")
else summary="(skipped locally with --no-verify)"; fi
python3 - "$body" "$summary" <<'PY'
import sys; p, s = sys.argv[1:3]; t = open(p).read().replace("__VERIFY__", s); open(p, "w").write(t)
PY
scripts/gates/s-demo.sh >/dev/null 2>&1 || true
git fetch -q origin "$branch" 2>/dev/null || git update-ref -d "refs/remotes/origin/$branch" 2>/dev/null || true
git push -q -u origin HEAD --force-with-lease 2>&1 | tail -2
n=$(gh api "repos/$slug/pulls?head=$owner:$branch&state=open" --jq '.[0].number // empty')
if [ -n "$n" ]; then
  gh api -X PATCH "repos/$slug/pulls/$n" -F body=@"$body" -f title="$title" >/dev/null; say "updated PR #$n"
else
  n=$(gh api "repos/$slug/pulls" -f title="$title" -f head="$branch" -f base=main -F body=@"$body" -F draft=$draft --jq .number)
  say "opened PR #$n"
fi
gh api -X POST "repos/$slug/issues/$n/assignees" -f 'assignees[]=seattlecyclist' >/dev/null 2>&1 || true
# The Auto-merge workflow enables squash auto-merge on open; this is the belt to its braces.
gh api -X PUT "repos/$slug/pulls/$n/ccr/auto_merge" -f merge_method=squash >/dev/null 2>&1 || true
echo "https://github.com/$slug/pull/$n"
