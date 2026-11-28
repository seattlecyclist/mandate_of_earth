#!/usr/bin/env python3
"""Record a terminal demo: run commands, capture output, write a transcript (.txt) and a
self-contained HTML player (.html). Deterministic: durations, timestamps and temp paths are
normalised so re-recording an unchanged change gives identical files. No AI tokens.

  demo_record.py --name NAME [--title T] [--note "text before cmd N"...] -- 'cmd1' 'cmd2' ...
Writes docs/demos/NAME.txt and docs/demos/NAME.html (pass --out DIR to change), prints the .txt path.
Each command's output is trimmed to --max-lines (default 40, keeps head and tail). A failing command
is recorded with its exit code; the recorder exits 1 so a demo of a broken change is never published.
"""
import argparse, html, os, re, subprocess, sys

ap = argparse.ArgumentParser()
ap.add_argument("--name", required=True); ap.add_argument("--title", default="")
ap.add_argument("--out", default="docs/demos"); ap.add_argument("--max-lines", type=int, default=40)
ap.add_argument("--expect-fail", action="store_true", help="record a command that is meant to fail (negative demo)")
ap.add_argument("cmds", nargs="+")
a = ap.parse_args()

NORM = [(re.compile(r"\b(in|finished in|took|elapsed)\s+\d+(\.\d+)?m?s\b"), r"\1 <t>"),
        (re.compile(r"\[\s*\d+(\.\d+)?s\]"), "[<t>]"),
        (re.compile(r"\b\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(\.\d+)?Z?\b"), "<time>"),
        (re.compile(r"(/tmp|/var/folders)/[\w./-]+"), "<tmp>"),
        (re.compile(r"\x1b\[[0-9;]*m"), ""),
        (re.compile(r"(?m)^(\s*(?:clippy|fmt|test|total|GATE.*)\s+\w+\s+)\d+$"), r"\1<s>"),
        (re.compile(r"(total )\d+s"), r"\1<t>s")]
def norm(t):
    for r, s in NORM: t = r.sub(s, t)
    return t
def trim(t, n):
    L = t.rstrip("\n").split("\n")
    return t.rstrip("\n") if len(L) <= n else "\n".join(L[: n // 2] + [f"... ({len(L) - n} lines trimmed) ..."] + L[-(n // 2):])

head = subprocess.run(["git", "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip()
branch = subprocess.run(["git", "rev-parse", "--abbrev-ref", "HEAD"], capture_output=True, text=True).stdout.strip()
steps, bad = [], False
for c in a.cmds:
    p = subprocess.run(["bash", "-c", c], capture_output=True, text=True, env={**os.environ, "NO_COLOR": "1", "CARGO_TERM_COLOR": "never"})
    out = trim(norm(p.stdout + p.stderr), a.max_lines)
    steps.append((c, out, p.returncode))
    if p.returncode and not a.expect_fail: bad = True
title = a.title or a.name
os.makedirs(a.out, exist_ok=True)
txt = [f"# Demo: {title}", f"# branch {branch} @ {head}", ""]
for c, o, rc in steps:
    txt += [f"$ {c}", o, f"[exit {rc}]" if rc else "", ""]
open(f"{a.out}/{a.name}.txt", "w").write("\n".join(txt).rstrip() + "\n")
cards = "".join(
    f'<section><h2><span class="n">{i}/{len(steps)}</span> <code>{html.escape(c)}</code>'
    f'{"<b class=bad>exit %d</b>" % rc if rc else "<b class=ok>ok</b>"}</h2><pre>{html.escape(o)}</pre></section>'
    for i, (c, o, rc) in enumerate(steps, 1))
open(f"{a.out}/{a.name}.html", "w").write(f"""<!doctype html><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<title>{html.escape(title)}</title><style>:root{{color-scheme:light dark;--bg:#faf9f5;--fg:#1f1e1d;--card:#fff;--line:#e8e6dc;--ok:#2f7d4f;--bad:#b3392b}}
@media(prefers-color-scheme:dark){{:root{{--bg:#1a1918;--fg:#ece9e0;--card:#262523;--line:#3a3835;--ok:#6fcf97;--bad:#ff8a78}}}}
body{{margin:0;padding:24px 16px;background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,sans-serif}}main{{max-width:880px;margin:auto}}
h1{{font-size:22px}}section{{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:12px 16px;margin:14px 0}}
h2{{font-size:14px;margin:0 0 8px;display:flex;gap:8px;align-items:center;flex-wrap:wrap}}.n{{opacity:.6}}code{{font:13px ui-monospace,monospace}}
pre{{margin:0;overflow-x:auto;font:12.5px/1.45 ui-monospace,monospace}}.ok{{color:var(--ok)}}.bad{{color:var(--bad)}}</style>
<main><h1>{html.escape(title)}</h1><p>branch <code>{html.escape(branch)}</code> @ <code>{head}</code></p>{cards}</main>
""")
print(f"{a.out}/{a.name}.txt")
sys.exit(1 if bad else 0)
