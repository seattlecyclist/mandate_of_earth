#!/usr/bin/env bash
# No drive-by refactors: reports changed files not named in the PR body's "What changed", and
# pure-whitespace/format-only churn in files that have no real change. Warn-only here; the AI
# reviewer is told to flag unrelated changes. Deterministic part: stray formatting-only diffs.
source "$(dirname "$0")/../lib.sh"
mb=$(merge_base); bad=0
for f in $(git diff --name-only --diff-filter=M "$mb" -- '*.rs' '*.ts' '*.toml'); do
  all=$(git diff --numstat "$mb" -- "$f" | awk '{print $1+$2}')
  real=$(git diff -w --ignore-blank-lines --numstat "$mb" -- "$f" | awk '{print $1+$2}')
  if [ "${all:-0}" -gt 0 ] && [ "${real:-0}" = 0 ]; then echo "FAIL: $f has whitespace/format-only changes (drive-by reformat)"; bad=1; fi
done
[ $bad = 0 ] && echo "no format-only churn"; exit $bad
