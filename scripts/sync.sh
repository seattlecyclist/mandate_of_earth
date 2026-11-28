#!/usr/bin/env bash
# Rebase the current branch onto origin/main. Auto-resolves Cargo.lock conflicts
# (take main's, regenerate with `cargo update -w`). Any other conflict stops and lists files.
source "$(dirname "$0")/lib.sh"
fetch_base
[ -z "$(git status --porcelain --untracked-files=no)" ] || die "uncommitted changes: commit or stash first"
[ "$(git rev-list --count HEAD.."$BASE")" = 0 ] && { say "already up to date with $BASE"; exit 0; }
git rebase "$BASE" >/dev/null 2>&1 && { say "rebased onto $BASE"; exit 0; }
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
say "rebased onto $BASE (Cargo.lock auto-resolved if needed)"
