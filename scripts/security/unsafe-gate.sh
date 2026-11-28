#!/usr/bin/env bash
# Fails if any workspace crate can use `unsafe` without review.
#
# The workspace sets `unsafe_code = "forbid"`. That only binds a crate whose
# Cargo.toml has `[lints] workspace = true`, so this gate checks that every
# member opts in and that no source tries to relax the lint. A crate that truly
# needs unsafe goes in scripts/security/unsafe-allowlist.txt, which is
# CODEOWNERS-protected and needs a security review.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

allow="scripts/security/unsafe-allowlist.txt"
fail=0

manifests=$(cargo metadata --format-version 1 --no-deps \
  | python3 -c 'import json,sys; [print(p["manifest_path"]) for p in json.load(sys.stdin)["packages"]]')

for m in $manifests; do
  dir=$(dirname "$m"); rel=${dir#"$PWD"/}
  if grep -v "^#" "$allow" 2>/dev/null | grep -qx "$rel" 2>/dev/null; then continue; fi
  # `[lints]` followed (before the next table) by `workspace = true`.
  if ! awk '/^\[lints\]/{f=1;next} /^\[/{f=0} f && /^workspace *= *true/{ok=1} END{exit !ok}' "$m"; then
    echo "unsafe-gate: $rel/Cargo.toml must contain [lints] workspace = true"; fail=1
  fi
  # No attribute or flag that relaxes unsafe_code, in source or build config.
  if hits=$(grep -rnE '(allow|warn|expect)\s*\(\s*unsafe_code' "$dir" --include='*.rs' 2>/dev/null); then
    echo "unsafe-gate: relaxing unsafe_code is not allowed:"; echo "$hits"; fail=1
  fi
done

if grep -rnE 'unsafe_code|-A *unsafe' .cargo 2>/dev/null; then
  echo "unsafe-gate: .cargo config must not change unsafe_code"; fail=1
fi
if ! grep -qE '^unsafe_code *= *"forbid"' Cargo.toml; then
  echo "unsafe-gate: workspace Cargo.toml must set unsafe_code = \"forbid\""; fail=1
fi

[ "$fail" = 0 ] && echo "unsafe-gate: ok ($(echo "$manifests" | wc -l) crates forbid unsafe)"
exit "$fail"
