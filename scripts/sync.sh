#!/usr/bin/env bash
# Rebase the current branch onto origin/main. Auto-resolves Cargo.lock conflicts
# (take main's, regenerate with `cargo update -w`). Any other conflict stops and lists files.
source "$(dirname "$0")/lib.sh"
fetch_base
[ -z "$(git status --porcelain --untracked-files=no)" ] || die "uncommitted changes: commit or stash first"
[ "$(git rev-list --count HEAD.."$BASE")" = 0 ] && { say "already up to date with $BASE"; exit 0; }
# Rebasing rewrites commit ids; demo transcripts name the commit they were recorded at. Remember old ids.
old=$(git log --format='%h|%at|%s' "$BASE"..HEAD)
remap_demos() {
  local changed=0
  while IFS='|' read -r h at subj; do
    n=$(git log --format='%h' --author-date-order "$BASE"..HEAD --grep="^$(printf '%s' "$subj" | sed 's/[][\.*^$/]/\\&/g')\$" | head -1)
    [ -n "$n" ] && [ "$n" != "$h" ] || continue
    for f in $(git diff --name-only "$BASE"...HEAD -- docs/demos '*.txt'); do
      grep -q "@ $h" "$f" 2>/dev/null && { sed -i "s/@ $h/@ $n/" "$f"; changed=1; }
    done
  done <<<"$old"
  [ $changed = 1 ] && git add -A docs/demos && git commit -q -m "Refresh demo commit ids after rebase" || true
}
git rebase "$BASE" >/dev/null 2>&1 && { remap_demos; say "rebased onto $BASE"; exit 0; }
while [ -d .git/rebase-merge ] || [ -d .git/rebase-apply ] || [ -d "$(git rev-parse --git-path rebase-merge)" ]; do
  conflicts=$(git diff --name-only --diff-filter=U)
  if [ "$conflicts" = "Cargo.lock" ]; then
    git checkout --ours Cargo.lock; cargo update -w -q; git add Cargo.lock
    GIT_EDITOR=true git rebase --continue >/dev/null 2>&1 && break || continue
  fi
  [ -n "$conflicts" ] || { echo "rebase stopped without conflicts (often untracked files that main now tracks, e.g. build output). Run: git status; git rebase --abort" >&2; exit 2; }
  echo "conflicts you must resolve (then: git add <files>; git rebase --continue; or git rebase --abort):" >&2
  echo "$conflicts" >&2; exit 2
done
remap_demos; say "rebased onto $BASE (Cargo.lock auto-resolved if needed)"
