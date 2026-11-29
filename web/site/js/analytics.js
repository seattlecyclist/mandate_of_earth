/* Google Tag Manager (GTM-K252DZJ8) with Consent Mode v2.
   Analytics storage stays denied until the visitor allows it. A Global Privacy Control signal counts as "decline".
   The choice is kept in this browser only (localStorage "moe-consent"). Load this script in <head>, without defer. */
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
    b.style.cssText = 'position:fixed;left:16px;right:16px;bottom:16px;max-width:520px;margin:0 auto;z-index:50;background:#17241c;color:#dfe6d8;border:1px solid #3d6b4f;padding:16px 18px;font:13px/1.6 IBM Plex Mono,ui-monospace,Menlo,monospace;box-shadow:0 8px 30px rgba(0,0,0,.45)';
    b.innerHTML = '<p style="margin:0 0 12px">We would like to count visits with Google Analytics, through Google Tag Manager, to learn which pages help. No ads, and nothing is sent unless you allow it.</p>' +
      '<button type="button" data-v="granted" style="font:600 12px IBM Plex Mono,ui-monospace,monospace;letter-spacing:.08em;padding:10px 16px;border:0;background:#b98a2e;color:#17241c;cursor:pointer">ALLOW</button> ' +
      '<button type="button" data-v="denied" style="font:600 12px IBM Plex Mono,ui-monospace,monospace;letter-spacing:.08em;padding:9px 16px;border:1px solid #5c7a66;background:transparent;color:#dfe6d8;cursor:pointer">DECLINE</button>';
    b.addEventListener('click', function (e) { var v = e.target.getAttribute && e.target.getAttribute('data-v'); if (v) choose(v); });
    d.body.appendChild(b);
  }
  d.addEventListener('DOMContentLoaded', function () {
    if (saved === null && !quiet) banner();
    d.querySelectorAll('[data-consent-open]').forEach(function (a) {
      a.addEventListener('click', function (e) { e.preventDefault(); banner(); });
    });
  });
})(window, document);
