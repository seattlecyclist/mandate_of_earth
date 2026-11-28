#!/usr/bin/env python3
"""Nightly result -> GitHub. usage: report.py <job> <pass|fail> [logfile]
fail: open (or comment on) one issue `Nightly failure: <job>` labelled nightly-failure + ws:<owner> of the crates
named in the log (mandate-<x> -> crates/<x>); that pauses those workstreams' PRs (gate s-paused).
pass: close that job's open issue."""
import json, os, re, subprocess, sys
job, result = sys.argv[1], sys.argv[2]; log = open(sys.argv[3]).read()[-6000:] if len(sys.argv) > 3 else ""
repo = os.environ["GITHUB_REPOSITORY"]; root = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
sys.path.insert(0, os.path.join(root, "scripts/gates")); import _own
def gh(*a): return subprocess.run(["gh", "api", *a], capture_output=True, text=True)
title = f"Nightly failure: {job}"
issues = json.loads(gh(f"repos/{repo}/issues?labels=nightly-failure&state=open&per_page=100").stdout or "[]")
mine = [i for i in issues if i["title"] == title]
if result == "pass":
    for i in mine: gh("-X", "PATCH", f"repos/{repo}/issues/{i['number']}", "-f", "state=closed", "-f", "state_reason=completed")
    sys.exit(0)
own = _own.load(root)
crates = set(re.findall(r"mandate-([a-z-]+)", log)) or ({"engine"} if job in ("mutation", "e2e") else set())
ws = sorted({w for c in crates if (w := _own.ws_of(own, f"crates/{c}/x"))}) or ["ws:foundation"]
run = os.environ.get("RUN_URL", "")
body = f"Nightly job `{job}` failed. {run}\n\nWorkstreams paused until this closes: {', '.join(ws)}\n\n```\n{log[-3000:]}\n```"
if mine: gh("-X", "POST", f"repos/{repo}/issues/{mine[0]['number']}/comments", "-f", f"body=Still failing. {run}")
else:
    args = ["-X", "POST", f"repos/{repo}/issues", "-f", f"title={title}", "-f", f"body={body}", "-f", "labels[]=nightly-failure"]
    for w in ws: args += ["-f", f"labels[]={w}"]
    gh(*args)
