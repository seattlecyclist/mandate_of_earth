#!/usr/bin/env bash
# Terminal demo recorder: the scripted stand-in for /annotated-terminal-demo-video.
#   scripts/demo.sh -n NAME [-t "Title"] 'cmd1' 'cmd2' ...   record those commands
#   scripts/demo.sh --video spec.json OUTDIR                  annotated MP4 + HTML player via tools/termdemo (needs node + the
#                                                            annotated-demo-video skill: WT=<skill dir>); for demos worth a video
#   scripts/demo.sh --auto                                   record the standard demo: diff stat + verify gates
# Output: docs/demos/NAME.txt (transcript, linked from the PR) and NAME.html (player). Deterministic.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
BASE=${BASE:-origin/main}
die() { echo "error: $*" >&2; exit 1; }
name=""; title=""; neg=()
while [ $# -gt 0 ]; do case $1 in
  -n) name=$2; shift ;; -t) title=$2; shift ;; --expect-fail) neg=(--expect-fail) ;;
  --video) shift; exec python3 tools/termdemo/termdemo.py "$@" ;;
  --auto) cmds=("git diff --stat $BASE...HEAD | tail -5" "scripts/verify.sh --skip demo"); break ;;
  *) break ;; esac; shift; done
[ "${cmds+x}" ] || cmds=("$@")
[ -n "$name" ] || name=$(git rev-parse --abbrev-ref HEAD | sed 's#.*/##')
[ ${#cmds[@]} -gt 0 ] || die "give at least one command, or --auto"
exec python3 scripts/demo_record.py --name "$name" --title "${title:-$name}" "${neg[@]}" -- "${cmds[@]}"
