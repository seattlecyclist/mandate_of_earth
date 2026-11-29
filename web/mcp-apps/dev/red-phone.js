// A stand-in for the game's Red Phone window (match-server + gateway), timing v2 (red-phone-spec.md): the seat's
// moment opens and the order box is live at once; the agent's draft lands after `draftAfter` s; the human then
// has 25 s to pick; an order after the draft makes the agent redraft (here after `redraft` s) and moves the
// deadline to now + 30 s. Times are server ms, as get_moment's `phone` sends them. `legacy` drops draft_at_ms and
// opened_at_ms and sends pick_until_ms = now before the draft, as the gateway on main does today.
const ok = (v) => ({ content: [{ type: "text", text: JSON.stringify(v) }] });
const fail = (t) => ({ isError: true, content: [{ type: "text", text: t }] });

export const OPTIONS = [
  { label: "Take Indiana, keep Gold quiet", pitch: "Push Illinois into Indiana. Raise troops in Missouri. Four-season truce with Gold.",
    policy: { weights: { military: 0.5, invest: 0.3, fortify: 0.2 }, reserve: 0.1, war: { declare_war_on: [], push: [{ from: "us-il", to: "us-in" }], raise: ["us-mo"], hold: ["us-tx"] } } },
  { label: "Ally with Gold, crush Blue", pitch: "Alliance with Gold. Hit Indiana and Ohio's flank together before Blue can dig in.",
    policy: { weights: { military: 0.7, invest: 0.2, fortify: 0.1 }, reserve: 0.05, war: { declare_war_on: [], push: [{ from: "us-il", to: "us-in" }, { from: "us-ia", to: "us-mn" }], raise: ["us-il", "us-ia"], hold: [] } } },
  { label: "Stab Gold in the back", pitch: "Break the peace. Take Tennessee and Mississippi while Gold's armies sit in Georgia.",
    policy: { weights: { military: 0.8, invest: 0.1, fortify: 0.1 }, reserve: 0, war: { declare_war_on: ["gold"], push: [{ from: "us-mo", to: "us-tn" }, { from: "us-la", to: "us-ms" }, { from: "us-ok", to: "us-ar" }], raise: ["us-mo"], hold: [] } } },
];
const BRIEF = "Blue is bleeding on two fronts and Gold wants a friend. Indiana is ours if we move now. Your call, commander.";

/** get_moment and command for one ringing window over a recorded moment, then the next moment with the outcome. */
export function redPhoneSim(moments, at, { draftAfter = 8, pickSecs = 25, redraft = 5, cap = 120, legacy = false } = {}) {
  const ms = () => Date.now(), t0 = ms();
  const s = { pick: null, order: null, draft_at: null, deadline: t0 + 90_000, redraftAt: null, drafts: 0 };
  const tick = () => {
    const t = ms();
    if (s.draft_at == null && t >= t0 + draftAfter * 1000) { s.draft_at = t0 + draftAfter * 1000; s.deadline = Math.min(t0 + cap * 1000, s.draft_at + (pickSecs + 10) * 1000); }
    if (s.redraftAt && t >= s.redraftAt) { s.draft_at = s.redraftAt; s.redraftAt = null; s.drafts++; }
    // The round closes early once the answer is final: a pick at once, the draft when the pick time is over.
    if (s.draft_at && !s.redraftAt && (s.pick != null || t >= s.draft_at + pickSecs * 1000) && (!s.order || s.draft_at > s.order.at * 1000)) s.deadline = Math.min(s.deadline, t);
    return t;
  };
  return {
    get_moment: () => {
      const t = tick(), base = moments[at];
      if (t < s.deadline) {
        return ok({ ...base, now_ms: t, seconds_left: Math.max(0, Math.round((s.deadline - t) / 1000)),
          phone: { ...(legacy ? {} : { opened_at_ms: t0, draft_at_ms: s.draft_at }),
            draft: s.draft_at ? { brief: s.drafts ? `Redrafted around your order: ${s.order?.text}` : BRIEF, confidence: 62, recommended: 0, options: OPTIONS } : null,
            pick: s.pick, order: s.order, pick_until_ms: s.draft_at ? s.draft_at + pickSecs * 1000 : legacy ? t : null, deadline_ms: s.deadline } });
      }
      const next = moments[at + 1], line = s.pick != null ? `Your call: ${OPTIONS[s.pick].label}` : s.order ? `Order followed: ${s.order.text}` : "No answer: your agent's plan stood";
      return ok({ ...next, now_ms: t, situation: { ...next.situation, digest: { ...next.situation.digest, events: [line, ...(next.situation.digest.events || [])] } } });
    },
    command: (a) => {
      const t = tick();
      if (t >= s.deadline) return fail("no_window: this moment has closed");
      if (a.order != null) {
        s.order = { text: String(a.order).slice(0, 140), at: t / 1000 }; s.pick = null;
        if (s.draft_at) { s.redraftAt = t + redraft * 1000; s.deadline = Math.min(t0 + cap * 1000, t + 30_000); }
        return ok({ accepted: true, order: s.order.text });
      }
      if (!s.draft_at) return fail("no_draft: no options yet");
      if (t >= s.draft_at + pickSecs * 1000) return fail("too_late: the pick time is over");
      if (!(a.pick >= 0 && a.pick < OPTIONS.length)) return fail("no_such_option: pick 0, 1 or 2");
      s.pick = a.pick; s.order = null;
      return ok({ accepted: true, pick: a.pick });
    },
  };
}
