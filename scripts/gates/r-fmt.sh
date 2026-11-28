#!/usr/bin/env bash
source "$(dirname "$0")/../lib.sh"; cargo fmt --all -- --check && echo "fmt ok"
