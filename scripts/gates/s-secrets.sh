#!/usr/bin/env bash
source "$(dirname "$0")/../lib.sh"
have gitleaks || { echo "gitleaks not installed locally (CI runs it): skipped"; exit 77; }
gitleaks detect --config .gitleaks.toml --redact --log-opts "$(merge_base)..HEAD" --no-banner --log-level error && echo "no secrets"
