/* Google Tag Manager (GTM-K252DZJ8) with Consent Mode v2.
   Analytics storage stays denied until the visitor allows it. A Global Privacy Control signal counts as "decline".
   The choice is kept in this browser only (localStorage "moe-consent"). Load this script in <head>, without defer. */
(function (w, d) {
  var ID = 'GTM-K252DZJ8', KEY = 'moe-consent';
  w.dataLayer = w.dataLayer || [];
  function gtag() { w.dataLayer.push(arguments); }
  var saved = null;
  try { saved = localStorage.getItem(KEY); } catch (e) {}
  if (navigator.globalPrivacyControl) saved = 'denied';
  var state = function (v) {
    return { ad_storage: 'denied', ad_user_data: 'denied', ad_personalization: 'denied', analytics_storage: v === 'granted' ? 'granted' : 'denied' };
  };
  gtag('consent', 'default', Object.assign(state(saved), { wait_for_update: 500 }));
  w.dataLayer.push({ 'gtm.start': Date.now(), event: 'gtm.js' });
  var s = d.createElement('script');
  s.async = true; s.src = 'https://www.googletagmanager.com/gtm.js?id=' + ID;
  d.head.appendChild(s);

  function choose(v) {
    try { localStorage.setItem(KEY, v); } catch (e) {}
    gtag('consent', 'update', state(v));
    var b = d.getElementById('moe-consent'); if (b) b.remove();
  }
  function banner() {
    if (d.getElementById('moe-consent')) return;
    var b = d.createElement('div'); b.id = 'moe-consent'; b.setAttribute('role', 'dialog'); b.setAttribute('aria-label', 'Analytics choice');
    b.style.cssText = 'position:fixed;left:16px;right:16px;bottom:16px;max-width:520px;margin:0 auto;z-index:50;background:var(--card,#F0EEE6);color:var(--ink,#141413);border:1px solid var(--line,#DCD7CA);border-radius:14px;padding:16px 18px;font:14px/1.5 var(--sans,system-ui);box-shadow:0 8px 30px rgba(0,0,0,.15)';
    b.innerHTML = '<p style="margin:0 0 12px">We would like to count visits with Google Analytics, through Google Tag Manager, to learn which pages help. No ads, and nothing is sent unless you allow it.</p>' +
      '<button type="button" data-v="granted" style="font:500 14px var(--sans,system-ui);padding:9px 16px;border-radius:10px;border:0;background:var(--clay,#D97757);color:#fff;cursor:pointer">Allow</button> ' +
      '<button type="button" data-v="denied" style="font:500 14px var(--sans,system-ui);padding:9px 16px;border-radius:10px;border:1px solid var(--line,#DCD7CA);background:transparent;color:inherit;cursor:pointer">Decline</button>';
    b.addEventListener('click', function (e) { var v = e.target.getAttribute && e.target.getAttribute('data-v'); if (v) choose(v); });
    d.body.appendChild(b);
  }
  d.addEventListener('DOMContentLoaded', function () {
    if (saved === null) banner();
    d.querySelectorAll('[data-consent-open]').forEach(function (a) {
      a.addEventListener('click', function (e) { e.preventDefault(); banner(); });
    });
  });
})(window, document);
