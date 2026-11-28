#!/usr/bin/env python3
"""A PR may only touch one workstream's folders (.github/OWNERSHIP.md). Exit 1 on violation, 77 to skip."""
import os, re, subprocess, sys
root = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
base = os.environ.get("BASE", "origin/main")
own = []  # (prefix, ws)
for line in open(f"{root}/.github/OWNERSHIP.md"):
    m = re.match(r"\|\s*\w+\s*\|\s*`(ws:[\w-]+)`\s*\|([^|]*)\|", line)
    if m:
        own += [(p.rstrip("/"), m.group(1)) for p in re.findall(r"`([^`]+)`", m.group(2))]
SHARED = ("Cargo.lock", "docs/demos/", "Cargo.toml")        # touched by everyone, never a violation
ADDITIVE = ("crates/types/",)                                # allowed, but should be its own small PR
mb = subprocess.run(["git", "merge-base", base, "HEAD"], capture_output=True, text=True).stdout.strip() or base
files = set(subprocess.check_output(["git", "diff", "--name-only", mb], text=True).split())
files |= set(subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard"], text=True).split())
body = open(os.environ["PR_BODY_FILE"]).read() if os.environ.get("PR_BODY_FILE") else ""
labels = os.environ.get("PR_LABELS", "")
def ws_of(f):
    best = None
    for p, ws in own:
        if f == p or f.startswith(p + "/"):
            if best is None or len(p) > len(best[0]): best = (p, ws)
    return best[1] if best else None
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
