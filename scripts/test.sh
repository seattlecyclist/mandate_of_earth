#!/usr/bin/env bash
# Fast local tests. Default: fmt + clippy + nextest on affected crates only.
#   scripts/test.sh              affected crates (what CI runs on a PR)
#   scripts/test.sh --all        whole workspace plus doctests
#   scripts/test.sh -p crate [-- name-filter]   one crate, tests only (no fmt/clippy), fastest inner loop
# Output is trimmed: on failure only the failing tests and the tail of the log are shown.
source "$(dirname "$0")/lib.sh"
mode=affected; pk=""
while [ $# -gt 0 ]; do case $1 in
  --all) mode=all ;;
  -p) mode=one; pk="-p $2"; shift ;;
  --) shift; break ;;
  *) die "unknown arg $1" ;;
esac; shift; done
filter=("$@")
run() { # run <log> cmd...  keeps output out of the terminal unless it fails
  local log=$1; shift
  if "$@" >"$log" 2>&1; then return 0; fi
  echo "FAILED: $*" >&2
  grep -E '^(error|warning: unused|FAIL|  --- STDERR|thread .* panicked)|^\s+(FAIL|SIGABRT)' "$log" | head -40 >&2 || true
  echo "--- tail of $log ---" >&2; tail -25 "$log" >&2; return 1
}
runner=(cargo test); have cargo-nextest && runner=(cargo nextest run --no-tests=pass)
case $mode in
  one) run "$OUT/test.log" "${runner[@]}" $pk "${filter[@]}" ;;
  all)
    cargo fmt --all -- --check
    run "$OUT/clippy.log" cargo clippy --workspace --all-targets -- -D warnings
    run "$OUT/test.log" "${runner[@]}" --workspace
    run "$OUT/doctest.log" cargo test --workspace --doc ;;
  affected)
    fetch_base
    cargo fmt --all -- --check
    pk=$(affected_flags)
    [ -z "$pk" ] && { echo "no affected crates"; exit 0; }
    echo "affected:$pk"
    run "$OUT/clippy.log" cargo clippy $pk --all-targets -- -D warnings
    run "$OUT/test.log" "${runner[@]}" $pk ;;
esac
echo "tests ok"
