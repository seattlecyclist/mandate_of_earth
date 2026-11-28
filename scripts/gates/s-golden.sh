#!/usr/bin/env bash
# Determinism guard: recorded matches (golden files) are the engine's bit-for-bit contract. The replay tests
# run in `check`; this gate stops a PR from quietly re-recording them to get green.
# Allowed only with "Golden-update: <why the engine's output legitimately changed>" in the PR body.
source "$(dirname "$0")/../lib.sh"
g=$(changed_files | grep -E '(^|/)golden/' || true)
[ -z "$g" ] && { echo "no golden files touched"; exit 0; }
echo "golden files changed:"; echo "$g" | head -8
if [ -n "${PR_BODY_FILE:-}" ] && grep -Eiq '^golden-update:\s*\S' "$PR_BODY_FILE"; then echo "Golden-update stated"; exit 0; fi
echo "FAIL: add 'Golden-update: <reason>' to the PR body (the reviewer checks the reason)."; exit 1
