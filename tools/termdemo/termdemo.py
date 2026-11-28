#!/usr/bin/env python3
"""Annotated terminal demo: run real commands, render their output as a page,
then record it with the annotated-demo-video skill (ringed blocks + captions)
into an MP4, a self-contained HTML player and a contact sheet.

usage: termdemo.py spec.json OUTDIR [--skill DIR]

spec.json:
{ "title": "...", "kicker": "...", "body": "one sentence for the title card",
  "cwd": "/path/to/repo", "env": {"K": "V"},
  "steps": [ { "cmd": "cargo test -p x", "title": "<=6 words", "body": "<=30 words",
               "chapter": "optional", "tail": 25, "head": 0, "filter": "optional regex" } ] }
"""
import html, json, os, re, subprocess, sys, time, urllib.request

def main():
    args = sys.argv[1:]
    skill = os.environ.get("WT", "/home/user/skills/annotated-demo-video")
    if "--skill" in args:
        i = args.index("--skill"); skill = args[i + 1]; del args[i:i + 2]
    spec = json.load(open(args[0])); out = os.path.abspath(args[1])
    site = os.path.join(out, "site"); os.makedirs(site, exist_ok=True)
    env = dict(os.environ, **spec.get("env", {}), TERM="dumb", CARGO_TERM_COLOR="never", NO_COLOR="1")
    blocks = []
    for i, st in enumerate(spec["steps"]):
        p = subprocess.run(["bash", "-lc", st["cmd"]], cwd=spec.get("cwd"), env=env,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        lines = re.sub(r"\x1b\[[0-9;]*[A-Za-z]", "", p.stdout).rstrip("\n").split("\n")
        if st.get("filter"):
            lines = [l for l in lines if re.search(st["filter"], l)]
        if st.get("head"):
            lines = lines[: st["head"]]
        if st.get("tail", 30) and len(lines) > st.get("tail", 30):
            n = st.get("tail", 30); lines = [f"… {len(lines) - n} earlier lines"] + lines[-n:]
        blocks.append((i, st, "\n".join(lines), p.returncode))
        print(f"[{i+1}/{len(spec['steps'])}] exit {p.returncode}: {st['cmd']}", file=sys.stderr)
    body = []
    for i, st, text, rc in blocks:
        status = "" if rc == 0 else f'<span class="rc">exit {rc}</span>'
        body.append(f'<section class="blk" id="s{i}"><div class="cmd"><span class="ps">$</span> '
                    f'{html.escape(st["cmd"])}{status}</div><pre>{html.escape(text)}</pre></section>')
    page = f"""<!doctype html><html><head><meta charset="utf-8"><title>{html.escape(spec['title'])}</title>
<style>
:root{{--bg:#0c0f14;--panel:#121821;--ink:#d8dee9;--muted:#7b8798;--accent:#e0a84a;--line:#1f2a38}}
body{{margin:0;background:var(--bg);color:var(--ink);font:17px/1.45 'Azeret Mono',ui-monospace,Menlo,monospace}}
header{{padding:28px 40px 8px}} h1{{font:600 22px system-ui,sans-serif;margin:0}} header p{{color:var(--muted);margin:6px 0 0;font-family:system-ui}}
main{{padding:12px 40px 400px;display:flex;flex-direction:column;gap:22px}}
.blk{{background:var(--panel);border:1px solid var(--line);border-radius:10px;padding:14px 18px;max-width:1240px}}
.cmd{{color:var(--accent);white-space:pre-wrap;word-break:break-all}} .ps{{color:var(--muted)}}
.rc{{margin-left:12px;color:#ff7b72}} pre{{margin:10px 0 0;white-space:pre;overflow:hidden;font-size:16px;color:var(--ink)}}
</style></head><body><header><h1>{html.escape(spec['title'])}</h1><p>{html.escape(spec.get('kicker',''))}</p></header>
<main>{''.join(body)}</main></body></html>"""
    open(os.path.join(site, "index.html"), "w").write(page)
    port = 8800 + os.getpid() % 150
    sb = {"title": spec["title"], "kicker": spec.get("kicker", ""),
          "note": "Recorded from real command output in the repository.",
          "base_url": f"http://127.0.0.1:{port}/index.html",
          "viewport": {"width": 1440, "height": 900}, "color_scheme": "dark",
          "steps": [{"shot": {"type": "title", "title": spec["title"], "body": spec.get("body", "")}}]}
    for i, st, _, _ in blocks:
        shot = {"selector": f"#s{i}", "title": st["title"], "body": st["body"]}
        if st.get("chapter"): shot["chapter"] = st["chapter"]
        if st.get("side"): shot["side"] = st["side"]
        sb["steps"].append({"shot": shot})
    sbp = os.path.join(out, "storyboard.json"); json.dump(sb, open(sbp, "w"), indent=1)
    srv = subprocess.Popen([sys.executable, "-m", "http.server", str(port), "--bind", "127.0.0.1", "--directory", site],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(50):
            try: urllib.request.urlopen(sb["base_url"]); break
            except Exception: time.sleep(0.1)
        subprocess.run(["node", os.path.join(skill, "scripts/record.cjs"), sbp, "--out", os.path.join(out, "rec")], check=True)
    finally:
        srv.kill()
    name = spec.get("name", "demo")
    subprocess.run([sys.executable, os.path.join(skill, "scripts/finish.py"), os.path.join(out, "rec"), "--name", name], check=True)
    for ext in ("mp4", "html"):
        print(os.path.join(out, "rec", f"{name}.{ext}"))
    print(os.path.join(out, "rec", "sheet.png"))

if __name__ == "__main__":
    main()
