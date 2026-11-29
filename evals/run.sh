#!/usr/bin/env bash
# Regression evals. evals/run.sh [ci|nightly|climb] [extra moe-eval args...]
#   ci       the committed synthetic corpus on this build (seconds)
#   nightly  2000 fresh scripted matches: determinism at scale, fun and balance
#   climb    the rules hill-climb; writes evals/out/proposals.md
# Real matches: moe-eval pull ... --out evals/local/real.jsonl, then
#   moe-eval regress evals/local/real.jsonl (evals/local is git-ignored; never commit it).
set -euo pipefail
cd "$(dirname "$0")/.."
job=${1:-ci}; shift || true
maps=data/maps/us.json,data/maps/brazil.json
cargo build -q --release -p mandate-evals
E=target/release/moe-eval
mkdir -p evals/out
case $job in
  ci)      $E regress evals/corpus/synthetic.jsonl --maps $maps --md evals/out/regress.md "$@" ;;
  nightly) $E synth --maps $maps --matches "${MATCHES:-2000}" --out evals/out/nightly.jsonl
           $E regress evals/out/nightly.jsonl --maps $maps --md evals/out/nightly.md --json evals/out/nightly.json "$@"
           $E climb --maps $maps --matches 200 --rounds 3 --md evals/out/proposals.md
           cat evals/out/nightly.md evals/out/proposals.md >> "${GITHUB_STEP_SUMMARY:-/dev/null}" ;;
  climb)   $E climb --maps $maps --md evals/out/proposals.md --json evals/out/proposals.json "$@" ;;
  *) echo "unknown job $job" >&2; exit 2 ;;
esac
