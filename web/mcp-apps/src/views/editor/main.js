// Charter editor (ui://charter/editor, opened by save_charter). Shows the charter the agent drafted,
// lets the player change it, checks it with save_charter through the host, and tells the agent.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc } from "../../lib/dom.js";

const BRIEF_MAX = 600;
const PATHS = [
  ["dominion", "Military", "Hold every rival capital, or 60% of the regions."],
  ["ascendancy", "Science", "Finish all 5 stages of the Frontier research track."],
  ["renown", "Culture", "Earn 3 times the next rival's Renown."],
  ["prosperity", "Economy", "Produce half the map's output for 4 seasons in a row."],
  ["concord", "Diplomacy", "Hold pacts with every rival and win the Assembly vote."],
];
const PLEDGES = [
  ["keep_every_pact", "Keep every pact you make"],
  ["never_declare_war", "Never declare war"],
  ["no_region_below", "Keep every region's wellbeing at or above"],
];

const ui = { charter: blank(), saved: null, busy: false };
function blank() { return { brief: "", pledges: [], risk: 3, victory: "prosperity" }; }

// ---------- render ----------
$("#paths").innerHTML = PATHS.map(([id, kind, what]) =>
  `<button type="button" class="path" role="radio" data-v="${id}"><small>${kind}</small><b>${id}</b>${esc(what)}</button>`).join("");
$("#risk").innerHTML = [1, 2, 3, 4, 5].map((n) => `<button type="button" class="seg" role="radio" data-v="${n}" aria-label="Risk ${n}">${n}</button>`).join("");
$("#pledges").innerHTML = PLEDGES.map(([id, text]) =>
  `<label class="pledge" data-p="${id}"><input type="checkbox" value="${id}"><span>${esc(text)}</span>${id === "no_region_below" ? '<input type="number" min="0" max="100" value="40" aria-label="Lowest wellbeing">' : ""}</label>`).join("");

function show() {
  const c = ui.charter;
  if ($("#brief").value !== c.brief) $("#brief").value = c.brief;
  $("#count").textContent = `${c.brief.length} / ${BRIEF_MAX}`;
  const n = c.brief.split(/\n+|(?<=[.!?])\s+/).filter((s) => s.trim()).length;
  $("#lines").textContent = n ? `${n} line${n > 1 ? "s" : ""} your agent can cite` : "";
  document.querySelectorAll(".path").forEach((b) => b.setAttribute("aria-checked", String(b.dataset.v === c.victory)));
  document.querySelectorAll(".seg").forEach((b) => b.setAttribute("aria-checked", String(+b.dataset.v === c.risk)));
  const held = pledgeIds(c.pledges);
  document.querySelectorAll(".pledge").forEach((l) => {
    const on = held.includes(l.dataset.p);
    l.querySelector("input[type=checkbox]").checked = on;
    l.classList.toggle("off", !on && held.length >= 3);
    const num = l.querySelector("input[type=number]");
    const p = c.pledges.find((x) => x.startsWith("no_region_below:"));
    if (num && p && document.activeElement !== num) num.value = p.split(":")[1];
  });
  const dirty = ui.saved && JSON.stringify(c) !== JSON.stringify(ui.saved);
  const problem = check(c);
  $("#save").disabled = ui.busy || !!problem || !dirty;
  $("#undo").disabled = ui.busy || !dirty;
  if (dirty) status(problem || "Changed. Save to check it with the game and hand it to your agent.", problem ? "bad" : "");
}
const pledgeIds = (ps) => ps.map((p) => p.split(":")[0]);
function status(text, kind = "") { const s = $("#status"); s.textContent = text; s.className = "status grow " + kind; }

/** The same checks the gateway makes, so the player sees a problem before saving. */
export function check(c) {
  if (!c.brief.trim()) return "The brief can't be empty.";
  if (c.brief.length > BRIEF_MAX) return `The brief is over ${BRIEF_MAX} characters.`;
  if (c.pledges.length > 3) return "Up to 3 pledges.";
  const floor = c.pledges.find((p) => p.startsWith("no_region_below:"));
  if (floor && !/^no_region_below:(\d|[1-9]\d|100)$/.test(floor)) return "The wellbeing floor must be 0 to 100.";
  return null;
}

// ---------- edits ----------
const edit = (f) => { f(ui.charter); show(); };
$("#brief").addEventListener("input", (e) => edit((c) => { c.brief = e.target.value; }));
$("#paths").addEventListener("click", (e) => { const b = e.target.closest(".path"); if (b) edit((c) => { c.victory = b.dataset.v; }); });
$("#risk").addEventListener("click", (e) => { const b = e.target.closest(".seg"); if (b) edit((c) => { c.risk = +b.dataset.v; }); });
$("#pledges").addEventListener("input", (e) => {
  const l = e.target.closest(".pledge"); if (!l) return;
  const id = l.dataset.p, box = l.querySelector("input[type=checkbox]"), num = l.querySelector("input[type=number]");
  if (e.target === num) box.checked = true;
  edit((c) => {
    c.pledges = c.pledges.filter((p) => p.split(":")[0] !== id);
    if (box.checked && c.pledges.length < 3) c.pledges.push(num ? `${id}:${Math.round(+num.value)}` : id);
  });
});
$("#undo").addEventListener("click", () => { ui.charter = structuredClone(ui.saved); show(); status("Back to the saved charter."); });

// ---------- host ----------
function take(c, by) {
  ui.charter = { ...blank(), ...c, pledges: [...(c.pledges || [])] };
  ui.saved = structuredClone(ui.charter);
  $("#by").textContent = by;
  $("#app").removeAttribute("aria-busy");
  show();
}
const app = await connect({ name: "mandate-charter-editor", version: "1" }, {
  input: (args) => { take(args, "· drafted by your agent"); status("Checking your agent's draft…"); },
  result: (r) => {
    const err = resultError(r);
    if (err) { status(err, "bad"); $("#save").disabled = !!check(ui.charter); return; }
    const d = resultData(r);
    if (d?.charter) take(d.charter, $("#by").textContent || "");
    status("Checked by the game. Your agent can use it to join a room.", "ok");
  },
  cancelled: () => status("Your agent stopped before the charter was checked.", "bad"),
});
$("#save").addEventListener("click", async () => {
  const c = structuredClone(ui.charter);
  ui.busy = true; show(); status("Checking with the game…");
  try {
    const r = await app.call("save_charter", c);
    const err = resultError(r);
    if (err) { status(err, "bad"); return; }
    take(resultData(r)?.charter || c, "· edited by you");
    status("Saved. Your agent now has this version.", "ok");
    await app.context(`The player edited their charter in the charter view and saved it. Use exactly this charter from now on: ${JSON.stringify(c)}`, { charter: c });
  } catch (e) {
    status("The game could not be reached: " + e.message, "bad");
  } finally { ui.busy = false; show(); }
});
