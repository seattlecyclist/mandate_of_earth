import unittest, review as r
DIFF = """diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,2 +1,4 @@
 keep
+added one
 ctx
+added two
"""
class T(unittest.TestCase):
    def test_added(self): self.assertEqual(r.added_lines(DIFF), {"a.rs": {2, 4}})
    def f(self, **k):
        d = dict(id="x", severity="high", category="correctness", file="a.rs", line=2, title="t", scenario="input 5 gives output 6 instead of 7 so total is wrong")
        d.update(k); return d
    def test_blocking_needs_added_line(self):
        b, fu = r.validate([self.f(), self.f(id="y", line=1)], r.added_lines(DIFF))
        self.assertEqual([x["id"] for x in b], ["x"]); self.assertEqual(fu[0]["severity"], "medium")
    def test_vague_or_style_dropped(self):
        b, fu = r.validate([self.f(scenario="bad"), self.f(category="style"), self.f(severity="low", scenario="x"*30)], r.added_lines(DIFF))
        self.assertEqual(len(b), 0); self.assertEqual(len(fu), 1)
    def test_models(self):
        self.assertEqual(r.pick_model(["x\n\nCo-Authored-By: Claude Opus 5.5 <n>"]), "claude-fable-5-2")
        self.assertEqual(r.pick_model(["Co-Authored-By: Claude Sonnet 5.5 <n>"]), "claude-opus-5-5")
    def test_paths(self):
        self.assertTrue(r.is_sensitive(["crates/pii-vault/src/lib.rs"])); self.assertFalse(r.is_sensitive(["crates/engine/a.rs"]))
        self.assertTrue(r.docs_only(["docs/demos/a.txt", "README.md"])); self.assertFalse(r.docs_only(["crates/a.rs"]))
if __name__ == "__main__": unittest.main()

class Flow(unittest.TestCase):
    """Drive main() through pass 1 -> re-check -> hard stop with the GitHub and model calls mocked."""
    def run_main(self, state, body, model_out):
        import sys, json
        posted = []
        pr = {"head": {"sha": "H2"}, "body": body, "labels": [], "title": "t"}
        def gh(path, method="GET", data=None, accept=None, paginate=False, slurp=False):
            if accept: return DIFF
            if method != "GET": posted.append(data); return "{}"
            return json.dumps(pr)
        calls = []
        def model(m, s, u, fx=None): calls.append(m); return model_out
        r.gh, r.call_model = gh, model
        r.gh_list = lambda p: [{"filename": "a.rs"}] if "files" in p else ([{"commit": {"message": "m"}}] if "commits" in p else [])
        r.load_state = lambda repo, n: (1, state) if state else (None, None)
        sys.argv = ["r", "--pr", "1"]; import os; os.environ["ANTHROPIC_API_KEY"] = "k"
        return r.main(), calls, posted
    def blocking(self): return [dict(id="x", severity="high", category="correctness", file="a.rs", line=2, title="t", scenario="s"*30)]
    def test_recheck_resolves(self):
        st = {"pass": 1, "head": "H1", "resp": "z", "blocking": self.blocking(), "escalated": False, "followups": 0}
        rc, calls, _ = self.run_main(st, "Review-response: x: cannot happen", {"verdicts": [{"id": "x", "status": "resolved"}], "findings": []})
        self.assertEqual((rc, len(calls)), (0, 1))
    def test_recheck_unresolved_escalates_then_hard_stop(self):
        st = {"pass": 1, "head": "H1", "resp": "z", "blocking": self.blocking(), "escalated": False, "followups": 0}
        rc, calls, posted = self.run_main(st, "", {"verdicts": [{"id": "x", "status": "unresolved"}], "findings": []})
        self.assertEqual(rc, 1); self.assertIn("escalated", posted[0]["body"])
        st2 = {"pass": 2, "head": "H1", "resp": "z", "blocking": self.blocking(), "escalated": True, "followups": 0}
        rc, calls, _ = self.run_main(st2, "", {"findings": []})
        self.assertEqual((rc, len(calls)), (1, 0))                         # no model call after pass 2
    def test_clean_stays_clean(self):
        st = {"pass": 1, "head": "H1", "resp": "z", "blocking": [], "escalated": False, "followups": 0}
        rc, calls, _ = self.run_main(st, "", {"findings": []})
        self.assertEqual((rc, len(calls)), (0, 0))


class Api(unittest.TestCase):
    def test_skips_non_text_blocks_and_survives_errors(self):
        import io, json as j, urllib.request as u, os
        os.environ["ANTHROPIC_API_KEY"] = "k"
        body = j.dumps({"content": [{"type": "thinking", "thinking": "..."}, {"type": "text", "text": 'ok {"findings": []}'}]}).encode()
        old = u.urlopen; u.urlopen = lambda *a, **k: io.BytesIO(body)
        try: self.assertEqual(r.call_model("m", "s", "u"), {"findings": []})
        finally: u.urlopen = old
        def boom(*a, **k): raise r.urllib.error.URLError("down")
        u.urlopen = boom
        real_main = r.main
        try:
            r.main = lambda: r.call_model("m", "s", "u")
            self.assertEqual(r.safe_main(), 0)
        finally: u.urlopen = old; r.main = real_main
