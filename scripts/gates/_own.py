"""Shared: parse .github/OWNERSHIP.md into path-prefix -> ws label, and map files to workstreams."""
import re, subprocess
def load(root):
    own = []
    for line in open(f"{root}/.github/OWNERSHIP.md"):
        m = re.match(r"\|\s*\w+\s*\|\s*`(ws:[\w-]+)`\s*\|([^|]*)\|", line)
        if m: own += [(p.rstrip("/"), m.group(1)) for p in re.findall(r"`([^`]+)`", m.group(2))]
    return own
def ws_of(own, f):
    best = None
    for p, ws in own:
        if (f == p or f.startswith(p + "/")) and (best is None or len(p) > len(best[0])): best = (p, ws)
    return best[1] if best else None
def changed(base):
    mb = subprocess.run(["git", "merge-base", base, "HEAD"], capture_output=True, text=True).stdout.strip() or base
    files = set(subprocess.check_output(["git", "diff", "--name-only", mb], text=True).split())
    return files | set(subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard"], text=True).split())
