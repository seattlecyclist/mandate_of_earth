/* Google Tag Manager (GTM-K252DZJ8) with Consent Mode v2.
   Analytics storage stays denied until the visitor allows it. A Global Privacy Control signal counts as "decline".
   gtm.js itself is only fetched once consent is granted (stored "granted" on load, or right after ALLOW); never when
   denied, unset or under GPC. The choice is kept in this browser only (localStorage "moe-consent").
   Load this script in <head>, without defer. */
(function (w, d) {
  var ID = 'GTM-K252DZJ8', KEY = 'moe-consent';
  w.dataLayer = w.dataLayer || [];
  function gtag() { w.dataLayer.push(arguments); }
  // data-quiet on the script tag (sign-in and connector consent): no banner there, so its ALLOW is never confused with the page's own.
  var quiet = !!(d.currentScript && d.currentScript.hasAttribute('data-quiet'));
  var saved = null;
  try { saved = localStorage.getItem(KEY); } catch (e) {}
  if (navigator.globalPrivacyControl) saved = 'denied';
  var state = function (v) {
    return { ad_storage: 'denied', ad_user_data: 'denied', ad_personalization: 'denied', analytics_storage: v === 'granted' ? 'granted' : 'denied' };
  };
  gtag('consent', 'default', Object.assign(state(saved), { wait_for_update: 500 }));
  // Inject Tag Manager at most once per page, and only after consent is granted.
  function loadGtm() {
    if (w.__moeGtm || d.getElementById('moe-gtm')) return;
    w.__moeGtm = true;
    w.dataLayer.push({ 'gtm.start': Date.now(), event: 'gtm.js' });
    var s = d.createElement('script');
    s.id = 'moe-gtm'; s.async = true; s.src = 'https://www.googletagmanager.com/gtm.js?id=' + ID;
    d.head.appendChild(s);
  }
  if (saved === 'granted') loadGtm();

  function choose(v) {
    try { localStorage.setItem(KEY, v); } catch (e) {}
    gtag('consent', 'update', state(v));
    if (v === 'granted') loadGtm();
    var b = d.getElementById('moe-consent'); if (b) b.remove();
  }
  // Desktop: the floating box. Phones (<=600px): a slim bar pinned to the bottom, short line, full text behind "Details".
  var CSS = '#moe-consent{position:fixed;left:16px;right:16px;bottom:16px;max-width:520px;margin:0 auto;z-index:50;box-sizing:border-box;background:#17241c;color:#dfe6d8;border:1px solid #3d6b4f;padding:16px 18px;font:13px/1.6 IBM Plex Mono,ui-monospace,Menlo,monospace;box-shadow:0 8px 30px rgba(0,0,0,.45)}' +
    '#moe-consent p{margin:0 0 12px}#moe-consent .moe-c-short,#moe-consent .moe-c-more{display:none}' +
    '#moe-consent button{font:600 12px IBM Plex Mono,ui-monospace,monospace;letter-spacing:.08em;padding:10px 16px;border:0;cursor:pointer}' +
    '#moe-consent .moe-c-allow{background:#b98a2e;color:#17241c}' +
    '#moe-consent .moe-c-deny{padding:9px 16px;border:1px solid #5c7a66;background:transparent;color:#dfe6d8}' +
    '@media (max-width:600px){' +
      '#moe-consent{left:0;right:0;bottom:0;max-width:none;display:flex;flex-wrap:wrap;align-items:center;gap:6px 8px;border-width:1px 0 0;padding:6px 12px calc(6px + env(safe-area-inset-bottom));font-size:11px;line-height:1.35;box-shadow:0 -4px 16px rgba(0,0,0,.4)}' +
      '#moe-consent .moe-c-long{display:none;flex:1 1 100%;margin:0}#moe-consent.moe-c-open .moe-c-long{display:block}' +
      '#moe-consent .moe-c-short{display:block;flex:1 1 0;min-width:0;margin:0}' +
      '#moe-consent .moe-c-more{display:inline;padding:0;margin:0;min-height:0;background:none;border:0;color:#b98a2e;font:inherit;letter-spacing:0;text-decoration:underline}' +
      '#moe-consent .moe-c-allow,#moe-consent .moe-c-deny{min-height:44px;padding:0 12px;letter-spacing:.04em;flex:none}' +
    '}';
  function banner() {
    if (d.getElementById('moe-consent')) return;
    if (!d.getElementById('moe-consent-css')) {
      var st = d.createElement('style'); st.id = 'moe-consent-css'; st.textContent = CSS; d.head.appendChild(st);
    }
    var b = d.createElement('div'); b.id = 'moe-consent'; b.setAttribute('role', 'dialog'); b.setAttribute('aria-label', 'Analytics choice');
    b.innerHTML = '<p class="moe-c-long" id="moe-consent-long">We would like to count visits with Google Analytics, through Google Tag Manager, to learn which pages help. No ads, and nothing is sent unless you allow it.</p>' +
      '<p class="moe-c-short">Count visits with Google Analytics? <button type="button" class="moe-c-more" aria-expanded="false" aria-controls="moe-consent-long">Details</button></p>' +
      '<button type="button" data-v="granted" class="moe-c-allow">ALLOW</button> ' +
      '<button type="button" data-v="denied" class="moe-c-deny">DECLINE</button>';
    b.addEventListener('click', function (e) {
      var t = e.target;
      if (t.classList && t.classList.contains('moe-c-more')) {
        var open = b.classList.toggle('moe-c-open'); t.setAttribute('aria-expanded', open ? 'true' : 'false'); t.textContent = open ? 'Less' : 'Details';
        return;
      }
      var v = t.getAttribute && t.getAttribute('data-v'); if (v) choose(v);
    });
    d.body.appendChild(b);
  }
  d.addEventListener('DOMContentLoaded', function () {
    if (saved === null && !quiet) banner();
    d.querySelectorAll('[data-consent-open]').forEach(function (a) {
      a.addEventListener('click', function (e) { e.preventDefault(); banner(); });
    });
  });
})(window, document);
