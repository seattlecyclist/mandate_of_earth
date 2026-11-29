#!/usr/bin/env bash
# One nightly job, run locally or in CI:  scripts/nightly/run.sh full|fuzz|mutation|coverage|e2e|evals
# Exit 0 pass, 1 fail, 77 nothing to run yet (the folder/crate does not exist).
source "$(dirname "$0")/../lib.sh"
case ${1:?job} in
  full)     scripts/test.sh --all ;;
  fuzz)     [ -d fuzz ] || { echo "no fuzz/ yet"; exit 77; }
            targets=$(cargo fuzz list 2>/dev/null) || exit 77
            for t in $targets; do cargo +nightly fuzz run "$t" -- -max_total_time="${FUZZ_SECS:-300}" -rss_limit_mb=2048 || exit 1; done ;;
  mutation) # prove the engine's tests catch real bugs: fail if under 70% of mutants are caught
            cargo mutants -p mandate-engine --timeout 60 -j 2 --no-shuffle -o "$OUT/mutants" || true
            python3 - "$OUT/mutants/mutants.out/outcomes.json" <<'PY'
import json, sys
o = json.load(open(sys.argv[1]))["outcomes"]; c = sum(x["summary"] == "CaughtMutant" for x in o); m = sum(x["summary"] == "MissedMutant" for x in o)
r = c / max(1, c + m); print(f"caught {c} missed {m} ratio {r:.2f}"); sys.exit(0 if r >= 0.70 else 1)
PY
            ;;
  coverage) have cargo-llvm-cov || { echo "cargo-llvm-cov missing"; exit 77; }
            pct=$(cargo llvm-cov --workspace --summary-only 2>/dev/null | awk '/^TOTAL/ {gsub("%","",$10); print $10}')
            base=$(cat .github/coverage-baseline.txt 2>/dev/null || echo 0)
            echo "line coverage ${pct}% (baseline ${base}%)"
            python3 -c "import sys; sys.exit(0 if float('${pct:-0}') >= float('$base') - 1.0 else 1)" ;;
  e2e)      [ -x scripts/nightly/e2e-match.sh ] || { echo "no e2e match script yet (owned by ws:cli)"; exit 77; }
            scripts/nightly/e2e-match.sh ;;
  evals)    [ -x evals/run.sh ] || exit 77
            evals/run.sh nightly ;;
  *) die "unknown job" ;;
esac
