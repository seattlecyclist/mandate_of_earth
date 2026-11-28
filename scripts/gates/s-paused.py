#!/usr/bin/env python3
"""A failing nightly run opens an issue labelled `nightly-failure` + `ws:<x>`. While it is open, PRs touching
that workstream's folders are blocked here, except the PR that fixes it (body has `Closes|Fixes #<issue>`)."""
import json, os, re, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import _own
root = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
repo = os.environ.get("GITHUB_REPOSITORY")
if not repo or not os.environ.get("GH_TOKEN"): print("no GitHub context: skipped"); sys.exit(77)
r = subprocess.run(["gh", "api", f"repos/{repo}/issues?labels=nightly-failure&state=open&per_page=100"], capture_output=True, text=True)
if r.returncode: print("could not read issues: skipped"); sys.exit(77)
paused = {}
for i in json.loads(r.stdout):
    for l in i["labels"]:
        if l["name"].startswith("ws:"): paused.setdefault(l["name"], []).append(i["number"])
body = open(os.environ["PR_BODY_FILE"]).read() if os.environ.get("PR_BODY_FILE") else ""
fixes = {int(n) for n in re.findall(r"(?i)\b(?:closes|fixes|resolves)\s+#(\d+)", body)}
own = _own.load(root); bad = []
for f in sorted(_own.changed(os.environ.get("BASE", "origin/main"))):
    ws = _own.ws_of(own, f)
    if ws in paused and not (set(paused[ws]) & fixes): bad.append((ws, f, paused[ws]))
if bad:
    for ws, f, iss in bad[:6]: print(f"FAIL: {f} belongs to {ws}, paused by nightly failure #{iss[0]}")
    print("Fix the nightly failure first (a PR with 'Closes #N' for it is allowed through).")
    sys.exit(1)
print("no paused workstreams touched" + (f" (paused: {', '.join(paused)})" if paused else ""))
