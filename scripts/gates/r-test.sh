#!/usr/bin/env bash
source "$(dirname "$0")/../lib.sh"; pk=$(affected_flags); [ -z "$pk" ] && { echo "no affected crates"; exit 0; }
if have cargo-nextest; then cargo nextest run $pk --no-tests=pass 2>&1 | tail -40; else cargo test $pk 2>&1 | tail -40; fi; exit "${PIPESTATUS[0]}"
