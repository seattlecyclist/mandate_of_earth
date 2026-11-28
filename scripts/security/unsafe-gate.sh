#!/usr/bin/env bash
# Fails if any workspace crate can use `unsafe` without review.
#
# The workspace sets `unsafe_code = "forbid"`. That only binds a crate whose
# Cargo.toml has `[lints] workspace = true`, so this gate checks that every
# member opts in and that no source tries to relax the lint.
#
# Exceptions are per FILE, listed in scripts/security/unsafe-allowlist.txt
# (security review required). A crate holding a listed file may replace the
# workspace lints, but must keep `unsafe_code = "deny"`, and may relax the lint
# only inside the listed files. Real `unsafe` blocks, fns, impls and traits are
# refused everywhere, listed files included: the only accepted use today is
# `#[no_mangle]` exports, which the lint counts as unsafe.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

allow="scripts/security/unsafe-allowlist.txt"
fail=0

manifests=$(cargo metadata --format-version 1 --no-deps \
  | python3 -c 'import json,sys; [print(p["manifest_path"]) for p in json.load(sys.stdin)["packages"]]')

allowed_files=$(grep -vE '^\s*(#|$)' "$allow" 2>/dev/null || true)
for f in $allowed_files; do
  [ -f "$f" ] || { echo "unsafe-gate: allowlisted file $f does not exist"; fail=1; }
done

for m in $manifests; do
  dir=$(dirname "$m"); rel=${dir#"$PWD"/}
  mine=$(printf '%s\n' $allowed_files | grep "^$rel/" || true)
  if [ -n "$mine" ]; then
    # Reviewed exception: the crate's own lints must still deny unsafe_code.
    if ! awk '/^\[lints\.rust\]/{f=1;next} /^\[/{f=0} f && /^unsafe_code *= *"(deny|forbid)"/{ok=1} END{exit !ok}' "$m"; then
      echo "unsafe-gate: $rel/Cargo.toml must keep unsafe_code = \"deny\" under [lints.rust]"; fail=1
    fi
  elif ! awk '/^\[lints\]/{f=1;next} /^\[/{f=0} f && /^workspace *= *true/{ok=1} END{exit !ok}' "$m"; then
    # `[lints]` followed (before the next table) by `workspace = true`.
    echo "unsafe-gate: $rel/Cargo.toml must contain [lints] workspace = true"; fail=1
  fi
  # No attribute that relaxes unsafe_code, except inside an allowlisted file.
  hits=$(grep -rnE '(allow|warn|expect)\s*\(\s*unsafe_code' "$dir" --include='*.rs' 2>/dev/null \
    | while IFS=: read -r file rest; do printf '%s\n' $allowed_files | grep -qx "${file#"$PWD"/}" || echo "$file:$rest"; done || true)
  if [ -n "$hits" ]; then
    echo "unsafe-gate: relaxing unsafe_code is not allowed here:"; echo "$hits" | sed "s#$PWD/##"; fail=1
  fi
  # No real unsafe code anywhere (comments and strings aside, roughly).
  hits=$(grep -rnE '(^|[^_[:alnum:]"])unsafe[[:space:]]*(\{|fn[[:space:]]|impl[[:space:]<]|trait[[:space:]]|extern[[:space:]])' "$dir" --include='*.rs' 2>/dev/null | grep -vE ':[0-9]+:\s*//' || true)
  if [ -n "$hits" ]; then
    echo "unsafe-gate: unsafe code needs a security review first:"; echo "$hits" | sed "s#$PWD/##"; fail=1
  fi
done

if grep -rnE 'unsafe_code|-A *unsafe' .cargo 2>/dev/null; then
  echo "unsafe-gate: .cargo config must not change unsafe_code"; fail=1
fi
if ! grep -qE '^unsafe_code *= *"forbid"' Cargo.toml; then
  echo "unsafe-gate: workspace Cargo.toml must set unsafe_code = \"forbid\""; fail=1
fi

[ "$fail" = 0 ] && echo "unsafe-gate: ok ($(echo "$manifests" | wc -l) crates; reviewed exceptions: ${allowed_files:-none})"
exit "$fail"
