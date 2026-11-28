#!/usr/bin/env bash
# No new `unsafe` in Rust code. Allowlist: .github/unsafe-allowlist.txt (path prefixes, one per line).
source "$(dirname "$0")/../lib.sh"
mb=$(merge_base)
allow=.github/unsafe-allowlist.txt
{ git diff -U0 "$mb" -- '*.rs'; for f in $(git ls-files --others --exclude-standard -- '*.rs'); do echo "+++ b/$f"; sed 's/^/+/' "$f"; done; } |
awk '/^\+\+\+ b\//{f=substr($0,7)} /^\+[^+]/ && /(^|[^_a-zA-Z])unsafe([^_a-zA-Z]|$)/ && !/^\+\s*\/\// && !/unsafe_code/ {print f": "substr($0,2)}' > "$OUT/unsafe.txt"
if [ -f "$allow" ]; then grep -vFf <(grep -v '^#' "$allow" | sed '/^$/d' | sed 's/$/:/' ) "$OUT/unsafe.txt" > "$OUT/unsafe2.txt" || true; mv "$OUT/unsafe2.txt" "$OUT/unsafe.txt"; fi
if [ -s "$OUT/unsafe.txt" ]; then echo "FAIL: new unsafe code (add the path to $allow only with a security-thread sign-off):"; head -10 "$OUT/unsafe.txt"; exit 1; fi
echo "no new unsafe"
