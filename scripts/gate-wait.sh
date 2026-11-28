#!/usr/bin/env bash
# The single required check. Waits until every gate in REQUIRED has finished on the PR head commit
# and fails if any did not succeed (skipped/neutral count as ok). Adding a gate = add its job name to
# REQUIRED in .github/workflows/gate.yml; no branch-protection change needed.
# usage: gate-wait.sh <sha> [timeout_secs]   env: REQUIRED="a,b,c" GH_REPO=owner/repo
# After a PR body/label edit the head sha is unchanged, so the old failed run is still there until the re-run
# registers. FRESH_AFTER=<iso time> FRESH_NAMES="pr-demo,gates" makes those names wait for a run started after it.
set -uo pipefail
sha=$1; deadline=$(( $(date +%s) + ${2:-1500} )); repo=${GH_REPO:-$(git remote get-url origin | sed -E 's#.*github.com[:/]##; s#\.git$##')}
sleep "${GATE_SETTLE:-20}"   # let (re)triggered workflows register their runs
while :; do
  rows=$(gh api "repos/$repo/commits/$sha/check-runs?per_page=100" --paginate --jq '.check_runs[]|[.name,.status,(.conclusion//"-"),.started_at]|@tsv' | sort -k1,1 -k4,4r)
  pending=(); failed=()
  for n in ${REQUIRED//,/ }; do
    r=$(echo "$rows" | awk -F'\t' -v n="$n" '$1==n{print; exit}')   # newest run of that name
    [ -z "$r" ] && { pending+=("$n(not started)"); continue; }
    if [ -n "${FRESH_AFTER:-}" ] && [[ ",${FRESH_NAMES:-}," == *",$n,"* ]] && [[ "$(echo "$r" | cut -f4)" < "$FRESH_AFTER" ]]; then pending+=("$n(waiting for re-run)"); continue; fi
    st=$(echo "$r" | cut -f2); cc=$(echo "$r" | cut -f3)
    [ "$st" != completed ] && { pending+=("$n($st)"); continue; }
    case $cc in success|skipped|neutral) ;; *) failed+=("$n=$cc") ;; esac
  done
  [ ${#failed[@]} -gt 0 ] && { echo "gate FAILED: ${failed[*]}"; exit 1; }
  [ ${#pending[@]} -eq 0 ] && { echo "gate ok: $REQUIRED"; exit 0; }
  [ "$(date +%s)" -ge "$deadline" ] && { echo "gate timed out waiting for: ${pending[*]}"; exit 1; }
  echo "waiting: ${pending[*]}"; sleep 15
done
