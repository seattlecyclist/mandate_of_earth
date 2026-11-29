// The Red Phone: when the player's own moment opens, the live view rings. Timing v2 (red-phone-spec.md):
// the order box is live from the first second; while the agent reads the board one drafting panel counts
// up (never empty cards, no clock on the human); once its plan and two alternatives arrive the human has
// 25 s on the server's clock to pick; an order after the draft waits on the agent until the (movable)
// deadline. Picks and orders go through the app-only `command` tool. Hovering or picking a card shows
// its moves on the board.
import { $, esc } from "../../lib/dom.js";

const ORDER_MAX = 140, PICK_SECS = 25;
// Plain wording for the command tool's refusal codes.
const REFUSED = {
  too_late: "Too late: the line closed and your agent's plan stands.",
  no_window: "This moment has closed.",
  no_draft: "Your agent hasn't drafted its options yet. Send an order instead, or wait a moment.",
  not_your_seat: "Only the seat's owner can give orders.",
  no_such_option: "That option isn't on the table any more.",
  bad_order: "Orders are 1 to 140 characters.",
  bad_command: "Pick a card or write an order, not both.",
};

/**
 * Mount the phone. `preview(policy|null)` draws an option's moves on the map; `call(name, args)` is the
 * bridge's tool call. Returns { update(moment), ringing(), stop() }.
 */
export function redPhone({ preview, call }) {
  const el = $("#phone");
  let m = null, p = null, skew = 0, hover = null, pending = false, note = "", timer = 0, shown = "";
  let seen = null; // when this board first saw the current draft and order

  const now = () => Date.now() / 1000 + skew;
  const left = (t) => (t == null ? 0 : Math.max(0, t - now()));
  const draft = () => p?.draft;
  const options = () => (draft()?.options || []).slice(0, 3).map((o, i) => (o && (o.label || o.policy) ? [o, i] : null)).filter(Boolean);
  const canPick = () => !!draft() && p.pick == null && left(p.pick_until) > 0; // a pick is final at once (spec rule 4)
  const canOrder = () => !!p && left(p.deadline ?? p.pick_until) > 0;
  const ordered = () => !!p?.order && !(p.draft_at != null && p.draft_at > p.order.at); // still waiting on the agent

  /** RINGING (agent drafting), OPTIONS (human's 25 s), ORDERED (agent answering an order), DONE. */
  function state() {
    if (!p) return "";
    if (!canOrder()) return "done";
    if (!draft()) return "ringing";
    if (p.pick != null) return "options";
    if (p.order && ordered() && !canPick()) return "ordered";
    return "options";
  }

  function ring(f, col, label) {
    const c = 2 * Math.PI * 17;
    return `<svg viewBox="0 0 40 40" aria-hidden="true"><circle cx="20" cy="20" r="17" fill="none" stroke="#2f4a39" stroke-width="4"/>
      <circle cx="20" cy="20" r="17" fill="none" stroke="${col}" stroke-width="4" stroke-linecap="round" stroke-dasharray="${(c * f).toFixed(1)} ${c.toFixed(1)}" transform="rotate(-90 20 20)"/></svg>
      <b style="color:${col}">${label}</b>`;
  }
  function dial() {
    const st = state();
    if (st === "ringing") return `<span class="phone-ico" aria-hidden="true">☎</span>`; // no clock on the human yet
    if (st === "done") return ring(0, "#2f4a39", "·");
    if (st === "ordered") { const s = left(p.deadline), tot = Math.max(10, (p.deadline ?? 0) - (p.order?.at ?? now())); return ring(Math.min(1, s / tot), "#d9b25e", Math.ceil(s)); }
    const s = left(p.pick_until);
    return ring(Math.min(1, s / PICK_SECS), s > 6 ? "#d9b25e" : "#f0503b", Math.ceil(s));
  }

  function card([o, i]) {
    const d = draft(), rec = i === (d.recommended ?? 0), chosen = p.pick === i;
    const tag = i === 0 ? `Your agent's plan${d.confidence != null ? ` · ${Math.round(d.confidence)}%` : ""}` : `Gambit ${"AB"[i - 1]}`;
    return `<button class="opt${rec ? " rec" : ""}${chosen ? " chosen" : ""}" data-i="${i}" aria-pressed="${chosen}" ${canPick() && !pending ? "" : "disabled"}>
      <em>${esc(tag)}</em><b>${esc(o.label || `Option ${i + 1}`)}</b><span>${esc(o.pitch || "")}</span>${chosen ? '<i class="stamp">Your call</i>' : ""}</button>`;
  }

  function headline() {
    const st = state(), pick = p.pick != null ? draft()?.options?.[p.pick] : null;
    if (st === "done") {
      if (pick) return ["Your call", `${esc(pick.label || "")}. It plays when the season turns.`];
      if (p.order) return ["Line closed", ordered() ? "Your agent did not get to your order in time. Its plan stood." : `Your agent redrafted to follow your order: <q>${esc(p.order.text)}</q>`];
      return ["Line closed", draft() ? "No answer: your agent's plan stands." : "Your agent did not answer. Your seat keeps its current plan."];
    }
    if (st === "ringing") {
      const t = Math.max(0, Math.floor(now() - (p.opened_at ?? now())));
      return [`Your agent is reading the board · ${t} s`, p.order ? `Order sent: <q>${esc(p.order.text)}</q> Your agent will draft around it.` : "Give your agent an order now, or wait for its options."];
    }
    if (st === "ordered") return ["Order sent", `<q>${esc(p.order.text)}</q> Your agent is redrafting its plan to follow it.`];
    const more = ` You can change it for ${Math.ceil(left(p.pick_until))} more seconds.`;
    if (pick) return ["Your call is in", `${esc(pick.label || "")}. It plays when the season turns.`];
    if (p.order) return [ordered() ? "Order sent" : "Your agent redrafted", `<q>${esc(p.order.text)}</q> ${ordered() ? "Your agent is redrafting its plan to follow it." : "Here is its new plan."}${more}`];
    return [`Your call · ${Math.ceil(left(p.pick_until))} s`, esc(draft().brief || "Here are my plan and two alternatives. Your call, commander.")];
  }

  // Built once, so polling never wipes what the player is typing; render() fills in the parts.
  el.innerHTML = `
    <div class="ringbar"><div class="dial"></div><div class="grow"><div class="k brass" id="ph-h"></div><p class="brief" id="ph-sub"></p></div></div>
    <div class="opts" id="ph-opts"></div>
    <form class="order"><input type="text" name="order" maxlength="${ORDER_MAX}" autocomplete="off" placeholder="Give an order, e.g. hold Illinois at all costs" aria-label="Write an order (${ORDER_MAX} characters)"><button type="button" class="send">Send order</button></form>
    <p class="status" role="status" id="ph-note"></p>`;
  const form = el.querySelector("form");

  function render() {
    document.body.classList.toggle("phone-on", !!p);
    if (!p) { el.hidden = true; document.body.classList.remove("ringing"); shown = ""; return; }
    el.hidden = false;
    const st = state();
    shown = st;
    const live = st === "ringing" || (st === "options" && p.pick == null && !p.order);
    document.body.classList.toggle("ringing", live);
    el.querySelector(".ringbar").classList.toggle("live", live);
    el.querySelector(".ringbar").dataset.state = st;
    el.querySelector(".dial").innerHTML = dial();
    const [h, sub] = headline();
    $("#ph-h").textContent = h;
    $("#ph-sub").innerHTML = sub;
    // Only real plans are shown as choices: no placeholder cards before the draft arrives.
    $("#ph-opts").innerHTML = options().map(card).join("");
    // Never clear or blur what the player is typing; only a sent order empties the box.
    const can = canOrder() && !pending;
    for (const c of form.elements) if (c.disabled !== !can && !(can === false && c === document.activeElement && st !== "done")) c.disabled = !can;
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
        if (code === "too_late" || code === "no_window") p.deadline = p.pick_until = now();
      } else if (args.order) { form.order.value = ""; note = `Delivered to your agent: “${args.order}”`; }
      else note = "Your call is in.";
    } catch { note = "Can't reach the game. Try again."; Object.assign(p, prev); }
    pending = false; render(); draw();
  }

  // The map shows the hovered card, else the picked one, else the agent's plan.
  function draw() {
    const o = draft()?.options || [], i = hover ?? p?.pick ?? (draft() ? (draft().recommended ?? 0) : null);
    preview(i != null && o[i] ? o[i].policy || null : null);
  }

  el.addEventListener("pointerover", (e) => { const b = e.target.closest(".opt[data-i]"); const i = b ? +b.dataset.i : null; if (i !== hover) { hover = i; draw(); } });
  el.addEventListener("pointerleave", () => { hover = null; draw(); });
  el.addEventListener("focusin", (e) => { const b = e.target.closest(".opt[data-i]"); if (b) { hover = +b.dataset.i; draw(); } });
  el.addEventListener("click", (e) => { const b = e.target.closest(".opt[data-i]"); if (b && !b.disabled) command({ pick: +b.dataset.i }, { pick: +b.dataset.i, order: null }); });
  // Sent from the button and from Enter, never through form submission: a host frame without
  // allow-forms drops the submit event entirely.
  const send = () => {
    const text = form.order.value.trim().slice(0, ORDER_MAX);
    if (text && !form.order.disabled) command({ order: text }, { order: { text, at: now() }, pick: null });
  };
  el.addEventListener("click", (e) => { if (e.target.closest("button.send")) send(); });
  el.addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target.name === "order" && !e.isComposing) { e.preventDefault(); send(); } });
  el.addEventListener("submit", (e) => e.preventDefault());

  // Tick the dial and the counters; a change of state (options arrive, the line closes) re-renders.
  timer = setInterval(() => {
    if (!p) return;
    if (state() !== shown) { render(); draw(); return; }
    const d = el.querySelector(".dial");
    if (d) d.innerHTML = dial();
    $("#ph-h").textContent = headline()[0];
    $("#ph-sub").innerHTML = headline()[1];
  }, 250);

  // The board times the order and the redraft itself. The server's draft_at marks only the first draft and
  // its order time is seconds into the window (or on another clock), so neither can tell us whether the
  // agent has answered the order. A draft that changes after the order is the agent's redraft.
  function infer(next, same) {
    const t = now(), first = !same || !seen;
    if (first) seen = { sig: null, at: null, order: null, orderAt: null };
    if (next.order && next.order.text !== seen.order) {
      seen.order = next.order.text;
      seen.orderAt = same && p?.order?.text === next.order.text && p.order.at != null ? p.order.at : t;
    }
    const sig = next.draft ? JSON.stringify([next.draft.brief, next.draft.options.map((o) => o.label)]) : null;
    if (sig !== seen.sig) {
      // On first sight with an order already in, assume the agent has not answered it yet.
      seen.at = !sig ? null : first && next.order ? seen.orderAt - 1 : seen.sig == null && next.draft_at != null ? next.draft_at : t;
      seen.sig = sig;
    }
    next.draft_at = seen.at;
    if (next.order) next.order = { ...next.order, at: seen.orderAt };
  }

  return {
    /** A get_moment result: show the phone while the seat's propose window is open, hide it otherwise. */
    update(moment) {
      const next = normalize(moment);
      const at = moment?.now ?? (moment?.now_ms != null ? moment.now_ms / 1000 : null);
      if (next && at != null) skew = at - Date.now() / 1000;
      const same = p && m && m.match_id === moment?.match_id && m.season === moment?.season;
      m = moment;
      if (!next) { const had = !!p; p = null; render(); if (had) preview(null); return; }
      if (next.opened_at == null) next.opened_at = same ? p.opened_at : now(); // counted from when we first saw it
      infer(next, same);
      // Keep an optimistic pick or order until the server confirms or refuses it.
      p = same && pending ? { ...next, pick: p.pick, order: p.order } : { ...next };
      if (!same) { note = ""; hover = null; }
      render(); draw();
    },
    /** Poll fast while the line is open. */
    ringing: () => canOrder(),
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
  return {
    draft, pick: ph.pick ?? c?.pick ?? null, order,
    opened_at: secs(ph, "opened_at"), draft_at: secs(ph, "draft_at"),
    pick_until: secs(ph, "pick_until"), deadline: secs(ph, "deadline"),
  };
}

/** "What your call did": the seat owner's line about the last window, if the digest carries one. */
export function callLine(d) {
  const lc = d?.last_call;
  if (lc) return typeof lc === "string" ? lc : lc.text || null;
  return (d?.events || []).find((e) => /^(your call|no answer|order followed)/i.test(e)) || null;
}
