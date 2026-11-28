#!/usr/bin/env bash
source "$(dirname "$0")/../lib.sh"; pk=$(affected_flags); [ -z "$pk" ] && { echo "no affected crates"; exit 0; }
cargo clippy $pk --all-targets -- -D warnings 2>&1 | tail -40; exit "${PIPESTATUS[0]}"
