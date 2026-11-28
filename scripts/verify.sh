#!/usr/bin/env bash
# Run every deterministic gate exactly as CI does. One command, one table, no tokens.
#   scripts/verify.sh                 all gates
#   scripts/verify.sh --static|--rust only the static (parallel, no cargo) or the rust gates
#   scripts/verify.sh --skip demo,deny  /  --only size,ownership
#   scripts/verify.sh --body file.md   PR body to check (demo/size/ownership overrides)
# Gates live in scripts/gates/ (s-* static, r-* rust). Exit 0 pass, 1 fail, 77 skip.
# Results: target/verify/report.json (consumed by the AI reviewer) and target/verify/<gate>.log.
source "$(dirname "$0")/lib.sh"
sel=all; skip=","; only=""
while [ $# -gt 0 ]; do case $1 in
  --static) sel=s ;; --rust) sel=r ;;
  --skip) skip=",$2,"; shift ;; --only) only=",$2,"; shift ;;
  --body) export PR_BODY_FILE=$(realpath "$2"); shift ;;
  *) die "unknown arg $1" ;;
esac; shift; done
fetch_base; export BASE OUT
: > "$OUT/status.tsv"; rm -f "$OUT"/*.log "$OUT/affected.txt"
gates=$(ls scripts/gates | grep -E '^[sr]-' | sed -E 's/\.[a-z]+$//' | sort)
want() { local g=${1#?-}; [ "$sel" = all ] || [ "${1:0:1}" = "$sel" ] || return 1
  [[ -z $only || $only == *",$g,"* ]] && [[ $skip != *",$g,"* ]]; }
run_gate() { # run_gate name
  local n=$1 f s t=$(date +%s)
  f=$(ls scripts/gates/$n.* | head -1)
  local rc=0; "$f" >"$OUT/$n.log" 2>&1 || rc=$?
  [ $rc = 77 ] && s=SKIP || { [ $rc = 0 ] && s=PASS || s=FAIL; }
  printf '%s\t%s\t%s\n' "$n" "$s" $(( $(date +%s) - t )) >> "$OUT/status.tsv"
}
start=$(date +%s)
# Static gates in parallel, rust gates after (cargo serialises on its own lock anyway).
pids=(); for g in $gates; do [ "${g:0:1}" = s ] && want "$g" && { run_gate "$g" & pids+=($!); }; done
wait "${pids[@]}" 2>/dev/null || true
if [ "$sel" != s ]; then
  cargo xtask affected "$BASE" > "$OUT/affected.txt" 2>/dev/null || true
  for g in $gates; do [ "${g:0:1}" = r ] && want "$g" && run_gate "$g"; done
fi
fail=0
echo; printf '%-14s %-5s %s\n' GATE RESULT SECS
sort "$OUT/status.tsv" | while IFS=$'\t' read -r n s t; do printf '%-14s %-5s %s\n' "${n#?-}" "$s" "$t"; done
python3 - "$OUT" <<'PY'
import json, sys, os
out = sys.argv[1]; rows = [l.rstrip("\n").split("\t") for l in open(f"{out}/status.tsv")]
rep = {n: {"result": s, "secs": int(t), "log": open(f"{out}/{n}.log").read()[-4000:]} for n, s, t in rows}
json.dump(rep, open(f"{out}/report.json", "w"), indent=1)
PY
if grep -q $'\tFAIL\t' "$OUT/status.tsv"; then
  fail=1
  for n in $(awk -F'\t' '$2=="FAIL"{print $1}' "$OUT/status.tsv" | sort); do echo; echo "── ${n#?-} failed ──"; tail -30 "$OUT/$n.log"; done
fi
echo; echo "total $(( $(date +%s) - start ))s  ->  $([ $fail = 0 ] && echo ALL GATES PASSED || echo FAILED)"
exit $fail
