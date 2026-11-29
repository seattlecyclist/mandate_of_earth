// About the builder: top bar Personnel File (hover or click) and the corner Brass Seal (click).
const fine = matchMedia("(hover: hover) and (pointer: fine)");
function popover(trigger, panel, { hover = null } = {}) {
  let t;
  const isOpen = () => !panel.hidden;
  const set = (open, focusBack) => {
    panel.hidden = !open;
    trigger.setAttribute("aria-expanded", String(open));
    if (!open && focusBack) trigger.focus();
  };
  trigger.addEventListener("click", () => set(!isOpen()));
  if (hover) {
    hover.addEventListener("mouseenter", () => { if (!fine.matches) return; clearTimeout(t); t = setTimeout(() => set(true), 150); });
    hover.addEventListener("mouseleave", () => { if (!fine.matches) return; clearTimeout(t); t = setTimeout(() => set(false), 250); });
  }
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && isOpen()) set(false, true); });
  document.addEventListener("click", (e) => { if (isOpen() && !panel.contains(e.target) && !trigger.contains(e.target)) set(false); });
  return set;
}
const $ = (id) => document.getElementById(id);
const bd = $("bd");
if (bd) popover(bd.querySelector(".bd-trig"), $("bd-file"), { hover: bd });
const bs = $("bs");
if (bs) {
  const set = popover(bs, $("bs-card"));
  $("bs-card").querySelector(".bs-x").addEventListener("click", () => set(false, true));
}
