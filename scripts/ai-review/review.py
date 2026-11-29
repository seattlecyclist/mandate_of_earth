#!/usr/bin/env python3
"""Independent AI review, limited to high/critical bugs, with a hard stop. Python stdlib only.

Flow (all mechanics deterministic; the model is called at most twice per PR):
  pass 1  review the diff (+ a security pass for sensitive folders)  -> blocking = high/critical with a real line
  re-check (once)  judge only the pass-1 blocking findings against the author's fixes / `Review-response:` lines
  after that: no more model calls. Unresolved findings escalate (needs-human); label `review-override` clears.
Medium/low findings become follow-up issues (label review-followup) and are never raised on the PR again.

  review.py --pr N [--dry-run] [--fixture response.json] [--report target/verify/report.json]
env: GITHUB_REPOSITORY, GH_TOKEN, ANTHROPIC_API_KEY (absent -> skipped, exit 0)
"""
import argparse, hashlib, json, os, re, subprocess, sys, urllib.error, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
CFG = json.load(open(os.path.join(ROOT, ".github/review-config.json")))
MARK = "<!-- moe-ai-review "
BLOCKING = {"critical", "high"}
CATS = {"correctness", "security", "data-loss", "rules", "scope"}

# ---------- pure helpers (unit tested) ----------
def added_lines(diff):
    """{file: set(new line numbers that the diff adds)}"""
    out, f, n = {}, None, 0
    for l in diff.splitlines():
        if l.startswith("+++ b/"): f = l[6:]; out.setdefault(f, set())
        elif l.startswith("+++ "): f = None
        elif l.startswith("@@"):
            m = re.search(r"\+(\d+)", l); n = int(m.group(1)) if m else 0
        elif f and l.startswith("+"): out[f].add(n); n += 1
        elif f and not l.startswith("-") and not l.startswith("\\"): n += 1
    return out

def validate(findings, added):
    """Drop anything the model cannot back with a real added line and a concrete scenario.
    Returns (blocking, followups)."""
    block, follow = [], []
    for f in findings or []:
        try:
            sev = str(f["severity"]).lower(); cat = str(f.get("category", "")).lower()
            file, line, title, scen = f["file"], int(f["line"]), f["title"].strip(), f["scenario"].strip()
        except (KeyError, ValueError, TypeError, AttributeError):
            continue
        if cat not in CATS or not title or len(scen) < 25: continue          # style/vague: dropped
        anchored = line in added.get(file, set())
        item = {"id": re.sub(r"[^a-z0-9-]", "", str(f.get("id", "")).lower())[:40] or hashlib.sha1(title.encode()).hexdigest()[:8],
                "severity": sev, "category": cat, "file": file, "line": line, "title": title, "scenario": scen}
        if sev in BLOCKING and anchored: block.append(item)
        elif sev in BLOCKING | {"medium", "low"}: item["severity"] = sev if sev not in BLOCKING else "medium"; follow.append(item)
    return block, follow

def pick_model(commit_messages):
    m = " ".join(commit_messages).lower()
    return CFG["reviewer_by_author"]["opus"] if re.search(r"co-authored-by: claude opus", m) else CFG["reviewer_by_author"]["default"]

def is_sensitive(files): return any(f.startswith(p) for f in files for p in CFG["sensitive_paths"])
def docs_only(files): return all(any(f == p or f.startswith(p) for p in CFG["skip_paths_only"]) or f.startswith("docs/demos/") for f in files)
def responses(body): return "\n".join(re.findall(r"(?im)^review-response:.*$", body or ""))

# ---------- io ----------
def gh(path, method="GET", data=None, accept=None, paginate=False, slurp=False):
    cmd = ["gh", "api", "-X", method, path]
    if accept: cmd += ["-H", f"Accept: {accept}"]
    if paginate: cmd += ["--paginate"] + (["--slurp"] if slurp else [])
    for k, v in (data or {}).items(): cmd += ["-f" if isinstance(v, str) else "-F", f"{k}={v}"]
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode: raise RuntimeError(f"gh {path}: {r.stderr[:300]}")
    return r.stdout

def call_model(model, system, user, fixture=None):
    if fixture: return json.load(open(fixture))
    req = urllib.request.Request("https://api.anthropic.com/v1/messages", method="POST",
        headers={"x-api-key": os.environ["ANTHROPIC_API_KEY"], "anthropic-version": "2023-06-01", "content-type": "application/json"},
        data=json.dumps({"model": model, "max_tokens": 4000, "system": system, "messages": [{"role": "user", "content": user}]}).encode())
    blocks = json.load(urllib.request.urlopen(req, timeout=300)).get("content", [])
    text = next((b["text"] for b in blocks if b.get("type") == "text" and "text" in b), "")   # skip thinking/other blocks
    m = re.search(r"\{.*\}", text, re.S)
    return json.loads(m.group(0)) if m else {"findings": []}

def gh_list(path):
    pages = json.loads(gh(path, paginate=True, slurp=True) or "[]")
    return [x for p in pages for x in (p if isinstance(p, list) else [p])]

def load_state(repo, n):
    for c in gh_list(f"repos/{repo}/issues/{n}/comments?per_page=100"):
        if c["user"]["type"] == "Bot" and MARK in c["body"]:       # only the bot's own comment carries trusted state
            return c["id"], json.loads(re.search(re.escape(MARK) + r"(\{.*?\}) -->", c["body"], re.S).group(1))
    return None, None

def render(state, extra=""):
    b = state["blocking"]
    lines = [f"### Independent review: {'blocked' if b else 'no blocking issues'} (pass {state['pass']} of {CFG['max_passes']})", ""]
    if b:
        for f in b: lines += [f"- **{f['severity'].upper()} {f['category']}** `{f['file']}:{f['line']}` {f['title']}", f"  Scenario: {f['scenario']}"]
        lines += ["", "Fix it, or answer with a `Review-response: <id>: <why this cannot happen>` line in the PR body. "
                  "There is one re-check, then it escalates to a human. Anything else the reviewer saw was logged as a follow-up issue and will not be raised here."]
    if state.get("escalated"): lines += ["", "**Escalated: the re-check still found a blocking issue. Needs a human decision (label `review-override` to accept).**"]
    if state.get("followups"): lines += ["", f"{state['followups']} non-blocking item(s) logged as issues."]
    return "\n".join(lines) + f"\n\n{MARK}{json.dumps(state)} -->{extra}"

def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--pr", type=int, required=True)
    ap.add_argument("--dry-run", action="store_true"); ap.add_argument("--no-post", action="store_true", help="print instead of commenting/filing issues"); ap.add_argument("--fixture"); ap.add_argument("--report")
    a = ap.parse_args(); repo = os.environ.get("GITHUB_REPOSITORY") or "seattlecyclist/mandate_of_earth"
    pr = json.loads(gh(f"repos/{repo}/pulls/{a.pr}")); head, body = pr["head"]["sha"], pr.get("body") or ""
    labels = [l["name"] for l in pr["labels"]]
    files = [f["filename"] for f in gh_list(f"repos/{repo}/pulls/{a.pr}/files?per_page=100")]
    if docs_only(files): print("docs/demos only: no review needed"); return 0
    if not a.dry_run and not a.fixture and not os.environ.get("ANTHROPIC_API_KEY"): print("no ANTHROPIC_API_KEY: AI review skipped"); return 0
    cid, st = (None, None) if a.dry_run else load_state(repo, a.pr)
    resp = hashlib.sha1(responses(body).encode()).hexdigest()[:8]
    if st and st["head"] == head and st["resp"] == resp: result = st                       # idempotent: no tokens
    else:
        diff = gh(f"repos/{repo}/pulls/{a.pr}", accept="application/vnd.github.v3.diff")[: CFG["max_diff_chars"]]
        added = added_lines(diff)
        report = json.dumps({k: {"result": v["result"]} for k, v in json.load(open(a.report)).items()}) if a.report and os.path.exists(a.report) else "(gate results not provided)"
        commits = [c["commit"]["message"] for c in gh_list(f"repos/{repo}/pulls/{a.pr}/commits?per_page=100")]
        model = pick_model(commits)
        ctx = f"PR title: {pr['title']}\nPR purpose/body:\n{body[:3000]}\n\nDeterministic gate results: {report}\n\nDIFF:\n{diff}"
        rules = open(f"{HERE}/RULES.md").read()
        if a.dry_run: print(f"model={model} sensitive={is_sensitive(files)}\n{rules}\n{ctx[:1500]}..."); return 0
        recheck = bool(st and st["pass"] == 1 and st["blocking"])
        if st and st["pass"] >= CFG["max_passes"]: result = dict(st, head=head, resp=resp)         # hard stop: no model call
        elif st and not st["blocking"] and not recheck:
            result = dict(st, head=head, resp=resp)                                      # clean once, stays clean; no loop
        elif recheck:
            prompt = open(f"{HERE}/RECHECK.md").read()
            user = ctx + "\n\nFIRST-REVIEW FINDINGS:\n" + json.dumps(st["blocking"]) + "\n\nAUTHOR RESPONSES:\n" + responses(body)
            out = call_model(model, rules + "\n\n" + prompt, user, a.fixture)
            open_ids = {v["id"] for v in out.get("verdicts", []) if v.get("status") == "unresolved"}
            still = [f for f in st["blocking"] if f["id"] in open_ids or f["id"] not in {v["id"] for v in out.get("verdicts", [])}]
            new, _ = validate(out.get("findings"), added)
            blocking = still + new
            result = {"pass": 2, "head": head, "resp": resp, "blocking": blocking, "escalated": bool(blocking), "followups": st.get("followups", 0)}
        else:
            outs = [call_model(model, rules, ctx, a.fixture)]
            if is_sensitive(files): outs.append(call_model(CFG["security_model"], rules + "\n\n" + open(f"{HERE}/SECURITY.md").read(), ctx, a.fixture))
            block, follow = [], []
            for o in outs:
                b, f = validate(o.get("findings"), added); block += b; follow += f
            uniq = {}
            for f in block: uniq.setdefault(f["id"], f)
            block = list(uniq.values())
            for f in follow: file_followup(repo, a.pr, f) if not a.no_post else print("followup:", f["title"])
            result = {"pass": 1, "head": head, "resp": resp, "blocking": block, "escalated": False, "followups": len(follow)}
        text = render(result)
        if a.no_post: print(text)
        elif cid: gh(f"repos/{repo}/issues/comments/{cid}", "PATCH", {"body": text})
        else: gh(f"repos/{repo}/issues/{a.pr}/comments", "POST", {"body": text})
    if "review-override" in labels and result["blocking"]: print("review-override label: accepted by a human"); return 0
    if result["blocking"]: print(render(result).split(MARK)[0]); return 1
    print("AI review: no blocking issues"); return 0

def file_followup(repo, pr, f):
    key = hashlib.sha1(f"{f['file']}{f['title']}".encode()).hexdigest()[:10]
    try:
        if key in gh(f"repos/{repo}/issues?labels=review-followup&state=open&per_page=100"): return
        gh(f"repos/{repo}/issues", "POST", {"title": f"[review] {f['title']}", "labels[]": "review-followup",
           "body": f"From the independent review of #{pr}. Not blocking.\n\n`{f['file']}:{f['line']}` ({f['category']}, {f['severity']})\n\n{f['scenario']}\n\n<!-- key:{key} -->"})
    except RuntimeError as e: print("followup issue failed:", e, file=sys.stderr)

def safe_main():
    """The reviewer is advisory infrastructure: if the API or parsing breaks, say so and let the PR through
    (a broken reviewer must not block every merge). Real findings still block."""
    try: return main()
    except (urllib.error.URLError, json.JSONDecodeError, KeyError, RuntimeError, TimeoutError) as e:
        print(f"AI review unavailable ({type(e).__name__}: {str(e)[:200]}); not blocking", file=sys.stderr); return 0

if __name__ == "__main__": sys.exit(safe_main())
