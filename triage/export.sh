#!/usr/bin/env bash
# File the sanitized issue drafts from the triage job on the public tracker.
#   triage | triage/export.sh owner/repo     (needs `gh` signed in with issue write access, via GH_TOKEN at run time)
# Input: one JSON object per line {title, body, labels}. Nothing else is sent. Secrets never live in this repo.
set -euo pipefail
repo=${1:?owner/repo}
while IFS= read -r line; do
  [ -n "$line" ] || continue
  args=(-f "title=$(jq -r .title <<<"$line")" -f "body=$(jq -r .body <<<"$line")")
  while IFS= read -r l; do args+=(-f "labels[]=$l"); done < <(jq -r '.labels[]' <<<"$line")
  gh api "repos/$repo/issues" "${args[@]}" --jq '.html_url'
done
