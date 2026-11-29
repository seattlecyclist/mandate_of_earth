// Rules (ui://charter/rules, opened by get_rules): the versioned rules, each section folded under its heading.
// "Ask" sends a question about a section to the agent in the conversation.
import { connect, resultError } from "../../lib/bridge.js";
import { $, esc } from "../../lib/dom.js";

/** The small Markdown subset the rules use: headings, lists, tables, code blocks, `code` and **bold**. */
export function markdown(src) {
  const inline = (t) => esc(t).replace(/`([^`]+)`/g, "<code>$1</code>").replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
  const out = [], lines = src.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    if (l.startsWith("```")) { const code = []; while (++i < lines.length && !lines[i].startsWith("```")) code.push(lines[i]); out.push(`<pre><code>${esc(code.join("\n"))}</code></pre>`); continue; }
    const h = /^(#{1,3}) (.+)$/.exec(l);
    if (h) { out.push(`<h${h[1].length}>${inline(h[2])}</h${h[1].length}>`); continue; }
    if (l.startsWith("|")) {
      const rows = []; for (; i < lines.length && lines[i].startsWith("|"); i++) rows.push(lines[i].slice(1, -1).split("|").map((c) => c.trim())); i--;
      const [head, , ...body] = rows;
      out.push(`<table><thead><tr>${head.map((c) => `<th>${inline(c)}</th>`).join("")}</tr></thead><tbody>${body.map((r) => `<tr>${r.map((c) => `<td>${inline(c)}</td>`).join("")}</tr>`).join("")}</tbody></table>`);
      continue;
    }
    const li = /^(- |\d+\. )(.+)$/.exec(l);
    if (li) {
      const tag = li[1] === "- " ? "ul" : "ol", items = [];
      for (; i < lines.length && /^(- |\d+\. )/.test(lines[i]); i++) items.push(`<li>${inline(lines[i].replace(/^(- |\d+\. )/, ""))}</li>`); i--;
      out.push(`<${tag}>${items.join("")}</${tag}>`); continue;
    }
    if (l.trim()) out.push(`<p>${inline(l)}</p>`);
  }
  return out.join("\n");
}

let app = null;
function show(text) {
  const m = /^Rules version: (\S+)\s*/.exec(text);
  if (m) $("#version").textContent = `Mandate of Earth · Rules · version ${m[1]}`;
  const doc = $("#doc");
  doc.innerHTML = markdown(m ? text.slice(m[0].length) : text);
  doc.removeAttribute("aria-busy");
  // Each section folds under its heading, so the view stays short in the chat; the index opens one.
  const hs = [...doc.querySelectorAll("h2")];
  hs.forEach((h, i) => {
    const d = document.createElement("details"), sum = document.createElement("summary");
    d.id = "s" + i; d.className = "sec";
    sum.textContent = h.textContent;
    sum.insertAdjacentHTML("beforeend", `<button data-ask="${i}">Ask about this</button>`);
    h.before(d); d.append(sum);
    for (let n = h.nextSibling; n && n.nodeName !== "H2";) { const next = n.nextSibling; d.append(n); n = next; }
    h.remove();
  });
}
document.addEventListener("click", (e) => {
  const ask = e.target.closest("[data-ask]");
  if (ask) e.preventDefault(); // the button sits in the summary: don't fold the section
  if (ask && app) { ask.disabled = true; app.message(`Explain the "${$("#s" + ask.dataset.ask + " summary").firstChild.textContent}" part of the Mandate of Earth rules to me, with an example.`).catch(() => { ask.disabled = false; }); }
});

app = await connect({ name: "mandate-rules", version: "1" }, {
  result: (r) => {
    const err = resultError(r);
    if (err) { $("#doc").innerHTML = `<p class="status bad">${esc(err)}</p>`; return; }
    show((r.content || []).filter((c) => c.type === "text").map((c) => c.text).join("\n"));
  },
});
