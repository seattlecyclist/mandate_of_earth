#!/usr/bin/env bash
# Shared helpers for the PR lifecycle scripts. Source it; do not run it.
# Everything here is deterministic and token-free: agents call scripts, scripts do the mechanics.
set -euo pipefail
ROOT=$(git rev-parse --show-toplevel)
cd "$ROOT"
BASE=${BASE:-origin/main}
OUT=${VERIFY_OUT:-$ROOT/target/verify}
mkdir -p "$OUT"

die() { echo "error: $*" >&2; exit 1; }
say() { echo "• $*" >&2; }

# owner/repo from the origin remote, e.g. seattlecyclist/mandate_of_earth
repo_slug() {
  git remote get-url origin | sed -E 's#(git@github.com:|https://([^@/]+@)?github.com/)##; s#\.git$##'
}

fetch_base() {
  [ "${OFFLINE:-0}" = 1 ] && return 0
  git fetch -q origin "${BASE#origin/}" 2>/dev/null || say "could not fetch ${BASE}; using local ref"
}

merge_base() { git merge-base "$BASE" HEAD 2>/dev/null || echo "$BASE"; }

# Files changed vs main: committed, staged, unstaged and untracked.
changed_files() {
  { git diff --name-only --diff-filter=ACMRD "$(merge_base)"; git ls-files --others --exclude-standard; } | sort -u
}

# "-p a -p b" for the crates affected by this change (cached per HEAD+tree state by verify.sh).
affected_flags() {
  local f=$OUT/affected.txt
  if [ ! -s "$f" ] || [ "${REFRESH_AFFECTED:-0}" = 1 ]; then cargo xtask affected "$BASE" >"$f"; fi
  local pk=""; for c in $(cat "$f"); do pk="$pk -p $c"; done
  echo "$pk"
}

have() { command -v "$1" >/dev/null 2>&1; }
