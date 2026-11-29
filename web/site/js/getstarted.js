// "Get started" dialog: a short prompt to paste into any AI agent. The full steps live at /agent_install.
(function () {
  var dlg = document.getElementById("gs"), open = document.getElementById("gs-open");
  if (!dlg || !open) return;
  var text = document.getElementById("gs-text"), ok = document.getElementById("gs-ok");
  function show() {
    ok.textContent = "";
    if (dlg.showModal) dlg.showModal(); else dlg.setAttribute("open", "");
    if (window.gtag) try { gtag("event", "get_started_open"); } catch (e) {}
  }
  open.addEventListener("click", show);
  dlg.addEventListener("click", function (ev) { if (ev.target === dlg) dlg.close(); });
  if (location.hash === "#get-started") show();
  function done(m) { ok.textContent = m; }
  document.getElementById("gs-copy").addEventListener("click", function () {
    var t = text.textContent.trim();
    function fallback() {
      var r = document.createRange(); r.selectNodeContents(text);
      var s = getSelection(); s.removeAllRanges(); s.addRange(r);
      try { done(document.execCommand("copy") ? "Copied. Paste it into your agent." : "Press Ctrl+C or ⌘C to copy."); } catch (e) { done("Press Ctrl+C or ⌘C to copy."); }
    }
    if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(t).then(function () { done("Copied. Paste it into your agent."); }, fallback);
    else fallback();
  });
})();
