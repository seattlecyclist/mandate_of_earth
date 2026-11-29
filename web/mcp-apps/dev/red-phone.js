// A stand-in for the game's Red Phone window (match-server + gateway), for the test host: the seat's moment
// opens, the agent's draft lands after a few seconds, the player can pick or send an order until the 20 s
// cutoff (a later one replaces an earlier one), and the window closes at 30 s. Shapes follow get_moment's
// `phone` and the app-only `command` tool as agreed with the gateway.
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
export function redPhoneSim(moments, at, { draftAfter = 3, cutoff = 20, window = 30 } = {}) {
  const t0 = Date.now() / 1000, s = { pick: null, order: null };
  const now = () => Date.now() / 1000;
  return {
    get_moment: () => {
      const t = now(), base = moments[at];
      if (t < t0 + window) {
        return ok({ ...base, now: t, seconds_left: Math.max(0, Math.round(t0 + window - t)),
          phone: { draft: t >= t0 + draftAfter ? { brief: BRIEF, confidence: 62, recommended: 0, options: OPTIONS } : null,
            pick: s.pick, order: s.order, pick_until: t0 + cutoff, deadline: t0 + window } });
      }
      const next = moments[at + 1], line = s.pick != null ? `Your call: ${OPTIONS[s.pick].label}` : s.order ? `Order followed: ${s.order.text}` : "No answer: your agent's plan stood";
      return ok({ ...next, now: t, situation: { ...next.situation, digest: { ...next.situation.digest, events: [line, ...(next.situation.digest.events || [])] } } });
    },
    command: (a) => {
      const t = now();
      if (t >= t0 + window) return fail("no_window: this moment has closed");
      if (t > t0 + cutoff) return fail("too_late: the 20 second line has closed");
      if (a.order != null) { s.order = { text: String(a.order).slice(0, 140), at: t }; s.pick = null; return ok({ accepted: true, order: s.order.text }); }
      if (!(a.pick >= 0 && a.pick < OPTIONS.length)) return fail("no_such_option: pick 0, 1 or 2");
      s.pick = a.pick; s.order = null;
      return ok({ accepted: true, pick: a.pick });
    },
  };
}
