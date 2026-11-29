// The Red Phone: when the player's own moment opens, the live view rings. The agent's plan sits next to two
// alternatives it drafted, on the server's clock; the player picks one or writes an order through the
// app-only `command` tool, or lets it ride. Hovering or picking a card shows its moves on the board.
import { $, esc } from "../../lib/dom.js";

const ORDER_MAX = 140;
// Plain wording for the command tool's refusal codes.
const REFUSED = {
  too_late: "Too late: the line closed and your agent's plan stands.",
  no_window: "This moment has closed.",
  not_your_seat: "Only the seat's owner can give orders.",
  no_such_option: "That option isn't on the table any more.",
  bad_order: "Orders are 1 to 140 characters.",
  bad_command: "Pick a card or write an order, not both.",
};

/**
 * Mount the phone. `preview(policy|null)` draws an option's moves on the map; `call(name, args)` is the
 * bridge's tool call. Returns { update(moment), stop() }.
 */
export function redPhone({ preview, call }) {
  const el = $("#phone");
  let m = null, p = null, skew = 0, hover = null, pending = false, note = "", timer = 0, wasClosed = false;

  const now = () => Date.now() / 1000 + skew;
  const left = (t) => Math.max(0, (t ?? 0) - now());
  const draft = () => p?.draft;
  const options = () => (draft()?.options || []).slice(0, 3);
  // Until the cutoff a pick or an order can be replaced, so the line stays open after the first one.
  const open = () => !!p && left(p.pick_until) > 0;

  function dial() {
    const total = 20, s = p ? left(p.pick_until) : 0, f = Math.min(1, s / total), c = 2 * Math.PI * 17;
    const col = s > 6 ? "#d9b25e" : "#f0503b";
    return `<svg viewBox="0 0 40 40" aria-hidden="true"><circle cx="20" cy="20" r="17" fill="none" stroke="#2f4a39" stroke-width="4"/>
      <circle cx="20" cy="20" r="17" fill="none" stroke="${col}" stroke-width="4" stroke-linecap="round" stroke-dasharray="${(c * f).toFixed(1)} ${c.toFixed(1)}" transform="rotate(-90 20 20)"/></svg>
      <b style="color:${col}">${Math.ceil(s)}</b>`;
  }

  function card(o, i) {
    const d = draft(), rec = i === (d.recommended ?? 0), chosen = p.pick === i;
    const tag = i === 0 ? `Your agent's plan${d.confidence != null ? ` · ${Math.round(d.confidence)}%` : ""}` : `Gambit ${"AB"[i - 1]}`;
    return `<button class="opt${rec ? " rec" : ""}${chosen ? " chosen" : ""}" data-i="${i}" aria-pressed="${chosen}" ${open() && !pending ? "" : "disabled"}>
      <em>${esc(tag)}</em><b>${esc(o.label || `Option ${i + 1}`)}</b><span>${esc(o.pitch || "")}</span>${chosen ? '<i class="stamp">Your call</i>' : ""}</button>`;
  }

  function headline() {
    const more = open() ? ` You can change it for ${Math.ceil(left(p.pick_until))} more seconds.` : "";
    if (p.pick != null) return ["Your call is in", `${esc(options()[p.pick]?.label || "")}. It plays when the season turns.${more}`];
    if (p.order) return ["Order sent", `<q>${esc(p.order.text)}</q> Your agent is rewriting its plan to follow it.${more}`];
    if (!open()) return ["Line closed", draft() ? "No answer: your agent's plan stands." : "Your agent is answering this moment on its own."];
    if (!draft()) return ["The phone is ringing", "Your agent is reading the board. Its plans will appear here, or send an order now."];
    return [`Incoming · ${Math.ceil(left(p.pick_until))} s to call`, esc(draft().brief || "Here are my plan and two alternatives. Your call, commander.")];
  }

  // Built once, so polling never wipes what the player is typing; render() fills in the parts.
  el.innerHTML = `
    <div class="ringbar"><div class="dial"></div><div class="grow"><div class="k brass" id="ph-h"></div><p class="brief" id="ph-sub"></p></div></div>
    <div class="opts" id="ph-opts"></div>
    <form class="order"><input type="text" name="order" maxlength="${ORDER_MAX}" autocomplete="off" placeholder="Or write an order, e.g. hold Illinois at all costs" aria-label="Write an order (${ORDER_MAX} characters)"><button type="submit">Send order</button></form>
    <p class="status" role="status" id="ph-note"></p>`;
  const form = el.querySelector("form");

  function render() {
    document.body.classList.toggle("phone-on", !!p);
    if (!p) { el.hidden = true; document.body.classList.remove("ringing"); return; }
    el.hidden = false;
    const live = (open() && p.pick == null && !p.order) || !draft();
    document.body.classList.toggle("ringing", live);
    el.querySelector(".ringbar").classList.toggle("live", live);
    el.querySelector(".dial").innerHTML = dial();
    const [h, sub] = headline();
    $("#ph-h").textContent = h;
    $("#ph-sub").innerHTML = sub;
    // Only real plans are shown as choices: no placeholder cards before the draft arrives.
    $("#ph-opts").innerHTML = options().map((o, i) => (o && (o.label || o.policy) ? card(o, i) : "")).join("");
    const can = open() && !pending;
    for (const c of form.elements) c.disabled = !can;
    // Never clear what the player is typing; only a sent order empties the box.
    $("#ph-note").textContent = note;
  }

  async function command(args, optimistic) {
    if (!m || pending) return;
    const prev = { pick: p.pick, order: p.order };
    pending = true; note = ""; Object.assign(p, optimistic); render();
    try {
      const r = await call("command", { match_id: m.match_id, ...args });
      if (r?.isError) {
        const text = (r.content || []).map((c) => c.text || "").join(" ");
        const code = /^(\w+):/.exec(text)?.[1];
        note = REFUSED[code] || text || "The game refused that.";
        Object.assign(p, prev);
        if (code === "too_late") p.pick_until = now();
      } else if (args.order) form.order.value = "";
    } catch { note = "Can't reach the game. Try again."; Object.assign(p, prev); }
    pending = false; render(); draw();
  }

  // The map shows the hovered card, else the picked one, else the agent's plan.
  function draw() {
    const o = options(), i = hover ?? p?.pick ?? (draft() ? (draft().recommended ?? 0) : null);
    preview(i != null && o[i] ? o[i].policy || null : null);
  }

  el.addEventListener("pointerover", (e) => { const b = e.target.closest(".opt[data-i]"); const i = b ? +b.dataset.i : null; if (i !== hover) { hover = i; draw(); } });
  el.addEventListener("pointerleave", () => { hover = null; draw(); });
  el.addEventListener("focusin", (e) => { const b = e.target.closest(".opt[data-i]"); if (b) { hover = +b.dataset.i; draw(); } });
  el.addEventListener("click", (e) => { const b = e.target.closest(".opt[data-i]"); if (b && !b.disabled) command({ pick: +b.dataset.i }, { pick: +b.dataset.i, order: null }); });
  el.addEventListener("submit", (e) => {
    e.preventDefault();
    const text = e.target.order.value.trim().slice(0, ORDER_MAX);
    if (text) command({ order: text }, { order: { text, at: now() }, pick: null });
  });

  // Tick the dial once a second; closing the line re-renders the cards as disabled.
  timer = setInterval(() => {
    if (!p) return;
    const d = el.querySelector(".dial");
    if (d) d.innerHTML = dial();
    const closed = draft() && !open();
    if (closed !== wasClosed) { wasClosed = closed; render(); draw(); }
    else if (open() && (p.pick != null || p.order)) $("#ph-sub").innerHTML = headline()[1];
  }, 250);

  return {
    /** A get_moment result: show the phone while the seat's propose window is open, hide it otherwise. */
    update(moment) {
      const next = normalize(moment);
      const at = moment?.now ?? (moment?.now_ms != null ? moment.now_ms / 1000 : null);
      if (next && at != null) skew = at - Date.now() / 1000;
      const same = p && m && m.match_id === moment?.match_id && m.season === moment?.season;
      m = moment;
      if (!next) { const had = !!p; p = null; render(); if (had) preview(null); return; }
      // Keep an optimistic pick or order until the server confirms or refuses it.
      p = same && pending ? { ...next, pick: p.pick, order: p.order } : { ...next };
      if (!same) { note = ""; hover = null; }
      render(); draw();
    },
    ringing: () => !!p && (open() || !draft()),
    stop() { clearInterval(timer); },
  };
}

// The gateway nests the phone under `phone`; the match server's own names (`draft`, `commander`, `*_ms`,
// options carrying `answer`) are accepted too, so either side of the contract renders the same view.
const secs = (o, k) => o?.[k] ?? (o?.[`${k}_secs`] ?? (o?.[`${k}_ms`] != null ? o[`${k}_ms`] / 1000 : undefined));
function normalize(moment) {
  const ph = moment?.phone || (moment?.pick_until_ms != null || moment?.pick_until_secs != null ? moment : null);
  if (!ph) return null;
  const d = ph.draft || null, c = ph.commander || moment.commander || null;
  const draft = d && {
    ...d,
    recommended: d.recommended ?? 0,
    options: (d.options || []).map((o) => ({ ...o, policy: o.policy || o.answer?.policy || o.answer || null })),
  };
  const order = ph.order ?? (c?.order ? { text: c.order, at: c.at ?? c.at_secs } : null);
  return { draft, pick: ph.pick ?? c?.pick ?? null, order, pick_until: secs(ph, "pick_until"), deadline: secs(ph, "deadline") };
}

/** "What your call did": the seat owner's line about the last window, if the digest carries one. */
export function callLine(d) {
  const lc = d?.last_call;
  if (lc) return typeof lc === "string" ? lc : lc.text || null;
  return (d?.events || []).find((e) => /^(your call|no answer|order followed)/i.test(e)) || null;
}
