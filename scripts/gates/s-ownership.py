#!/usr/bin/env python3
"""A PR may only touch one workstream's folders (.github/OWNERSHIP.md). Exit 1 on violation, 77 to skip."""
import os, re, subprocess, sys
root = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
base = os.environ.get("BASE", "origin/main")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import _own
own = _own.load(root)
SHARED = ("Cargo.lock", "docs/demos/", "Cargo.toml")        # touched by everyone, never a violation
ADDITIVE = ("crates/types/",)                                # allowed, but should be its own small PR
files = _own.changed(base)
body = open(os.environ["PR_BODY_FILE"]).read() if os.environ.get("PR_BODY_FILE") else ""
labels = os.environ.get("PR_LABELS", "")
ws_of = lambda f: _own.ws_of(own, f)
touched, notes = {}, []
for f in sorted(files):
    if f.startswith(SHARED) or f == "Cargo.toml": continue
    ws = ws_of(f)
    if f.startswith(ADDITIVE): notes.append(f"{f}: shared types, keep additive and small")
    if ws: touched.setdefault(ws, []).append(f)
types_ws = {ws for ws, fs in touched.items() if all(f.startswith(ADDITIVE) for f in fs)}
core = {ws: fs for ws, fs in touched.items() if ws not in types_ws or len(touched) == 1}
for n in notes: print("note:", n)
if len(core) > 1 and "cross-ws" not in labels and not re.search(r"(?im)^cross-workstream:\s*\S+", body):
    print("FAIL: PR touches several workstreams:")
    for ws, fs in core.items(): print(f"  {ws}: {fs[0]}" + (f" (+{len(fs)-1})" if len(fs) > 1 else ""))
    print("Split it, or add a 'Cross-workstream: <reason>' line to the PR body (or the cross-ws label).")
    sys.exit(1)
print("ownership ok:", ", ".join(sorted(touched)) or "shared files only")
