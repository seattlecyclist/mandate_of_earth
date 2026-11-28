#!/usr/bin/env bash
# Unit tests for the pipeline scripts themselves (stdlib only, under a second).
source "$(dirname "$0")/../lib.sh"
scripts/tests/demo-fresh.sh && cd scripts/ai-review && python3 -m unittest -q test_review 2>&1 | tail -15; exit "${PIPESTATUS[0]}"
