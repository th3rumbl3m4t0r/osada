/* osada's look in the webmail (Round 53). maildot is served by osada at /mail/app/ (webmail.rs),
   the same origin as osada's pages, so it reads the look the account has from the copy osada's
   skin.js keeps (localStorage osada.skin: the skin, its base x11 or modern, a theme's sheet, night /
   day / as the device), and follows it when osada changes it (the storage event reaches the
   frame): html.skin-modern brings osada-look.css (skin.css's look without its left menu, plus
   maildot's panes), a theme's own sheet comes after it. Night / day and the accent are x11.js's,
   which maildot shares with osada already (x11.theme). Loaded in <head> after x11.js. */
(function () {
  'use strict';
  var KEY = 'osada.skin';
  var BASES = ['x11', 'modern'];
  var root = document.documentElement;

  function load() {
    var s = null;
    try { s = JSON.parse(localStorage.getItem(KEY)); } catch (e) { /* none */ }
    s = s || {};
    return {
      skin: typeof s.skin === 'string' ? s.skin : 'x11',
      base: BASES.indexOf(s.base) >= 0 ? s.base : 'x11',
      css: typeof s.css === 'string' && /^\/api\/themes\/\d+\.css\?v=\d+$/.test(s.css) ? s.css : null,
      mode: ['night', 'day', 'auto'].indexOf(s.mode) >= 0 ? s.mode : null
    };
  }

  var mq = window.matchMedia ? window.matchMedia('(prefers-color-scheme: light)') : null;
  var st = load();
  function followDevice() {
    if (st.mode !== 'auto' || !window.X11) return;
    var want = mq && mq.matches ? 'day' : 'night';
    if (window.X11.get().theme !== want) window.X11.set({ theme: want });
  }

  function sheet() {
    var old = document.getElementById('osada-theme');
    if (!st.css) { if (old) old.remove(); return; }
    if (old && old.getAttribute('href') === st.css) return;
    var l = document.createElement('link');
    l.rel = 'stylesheet'; l.id = 'osada-theme'; l.href = st.css;
    if (old) { l.onload = l.onerror = function () { old.remove(); }; old.id = ''; old.after(l); }
    else (document.head || root).appendChild(l);
  }

  var animT = 0;
  function apply(anim) {
    if (anim) {
      root.classList.add('skin-anim');
      clearTimeout(animT);
      animT = setTimeout(function () { root.classList.remove('skin-anim'); }, 500);
    }
    BASES.forEach(function (x) { root.classList.toggle('skin-' + x, st.base === x); });
    root.setAttribute('data-skin', st.skin);
    sheet();
    followDevice();
  }

  apply(false);
  if (mq) { if (mq.addEventListener) mq.addEventListener('change', followDevice); else if (mq.addListener) mq.addListener(followDevice); }
  window.addEventListener('storage', function (e) {
    if (e.key === KEY) { st = load(); apply(true); }
  });

  /* Round 54: a wrong passphrase. maildot's unlock row (keys, the reader, the editor) stays as it
     was when the passphrase is wrong, its error empty; a right one takes the row away. So when the
     row is still there a moment after unlock (and maildot has said nothing itself), it gets the
     class osada-wrong: a red field, the words in CSS (maildot-look.css), the passphrase selected to
     type again. Only a class: maildot's own nodes are not changed. Typing clears it. */
  function tried(el) {
    var row = el.closest('.unlock');
    if (!row) return;
    var scope = row.parentNode;
    setTimeout(function () {
      var now = row.isConnected ? row : (scope && scope.isConnected ? scope.querySelector('.unlock') : null);
      if (!now) return;
      if (/wrong|passphrase is needed/i.test(now.textContent)) return;
      now.classList.remove('osada-wrong');
      void now.offsetWidth;
      now.classList.add('osada-wrong');
      var i = now.querySelector('input[type="password"]');
      if (i) { i.focus(); i.select(); }
    }, 700);
  }
  document.addEventListener('click', function (e) {
    var b = e.target && e.target.closest ? e.target.closest('.unlock button') : null;
    if (b) tried(b);
  });
  document.addEventListener('keydown', function (e) {
    var t = e.target;
    if (e.key === 'Enter' && t && t.matches && t.matches('.unlock input[type="password"]')) tried(t);
  });
  document.addEventListener('input', function (e) {
    var r = e.target && e.target.closest ? e.target.closest('.unlock.osada-wrong') : null;
    if (r) r.classList.remove('osada-wrong');
  });
})();
