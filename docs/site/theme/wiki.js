/* the osada wiki: night / day and the accent (shared with osada's pages through the same
   localStorage key on this origin), the menu on narrow screens, copy buttons, and the search
   over search.json. */
(function () {
  'use strict';
  var KEY = 'x11.theme', root = document.documentElement, base = document.body.getAttribute('data-root') || '';

  function load() {
    var s = {};
    try { s = JSON.parse(localStorage.getItem(KEY)) || {}; } catch (e) {}
    return { theme: s.theme === 'day' ? 'day' : 'night', accent: /^#[0-9a-f]{6}$/i.test(s.accent || '') ? s.accent : '#3b8a3e' };
  }
  var cur = load();
  function apply() {
    root.classList.toggle('theme-night', cur.theme === 'night');
    root.classList.toggle('theme-day', cur.theme === 'day');
    root.style.setProperty('--accent', cur.accent);
    var b = document.querySelector('.x11-mode'), c = document.querySelector('.x11-accent');
    if (b) { b.textContent = cur.theme; b.title = 'night / day'; }
    if (c && c.value !== cur.accent) c.value = cur.accent;
  }
  function save() { try { localStorage.setItem(KEY, JSON.stringify(cur)); } catch (e) {} }
  apply();
  var mode = document.querySelector('.x11-mode'), acc = document.querySelector('.x11-accent');
  if (mode) mode.addEventListener('click', function () { cur.theme = cur.theme === 'day' ? 'night' : 'day'; save(); apply(); });
  if (acc) acc.addEventListener('input', function () { cur.accent = acc.value; save(); apply(); });

  // the menu on narrow screens
  var btn = document.getElementById('navbtn'), shade = document.getElementById('shade');
  if (btn) btn.addEventListener('click', function () { document.body.classList.toggle('nav-open'); });
  if (shade) shade.addEventListener('click', function () { document.body.classList.remove('nav-open'); });
  document.querySelectorAll('.side-nav a[href^="#"]').forEach(function (a) {
    a.addEventListener('click', function () { document.body.classList.remove('nav-open'); });
  });
  // the page you are on: its line in the menu in view
  var on = document.querySelector('.side-nav a.current');
  if (on && on.scrollIntoView) { var n = document.querySelector('.side-nav'); n.scrollTop = Math.max(0, on.offsetTop - n.clientHeight / 3); }

  // copy buttons on code
  document.querySelectorAll('.doc .code').forEach(function (box) {
    var b = document.createElement('button');
    b.type = 'button'; b.className = 'copy'; b.textContent = 'copy';
    b.addEventListener('click', function () {
      var t = box.querySelector('code').textContent;
      var done = function () { b.textContent = 'copied'; setTimeout(function () { b.textContent = 'copy'; }, 1200); };
      if (navigator.clipboard) navigator.clipboard.writeText(t).then(done, function () {});
    });
    box.appendChild(b);
  });

  // ---- search ----
  var list = document.getElementById('search-results');
  if (!list) return;
  var state = document.getElementById('search-state'), q = document.getElementById('q');
  var fold = function (s) { return s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase(); };
  var esc = function (s) { return s.replace(/[&<>"]/g, function (c) { return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]; }); };
  var pages = null;
  function count(hay, w) { var n = 0, i = hay.indexOf(w); while (i >= 0 && n < 30) { n++; i = hay.indexOf(w, i + w.length); } return n; }
  function snippet(text, words) {
    var f = fold(text), at = -1;
    words.forEach(function (w) { var i = f.indexOf(w); if (i >= 0 && (at < 0 || i < at)) at = i; });
    var from = Math.max(0, at - 80), s = text.slice(from, from + 240);
    var out = esc(s), fs = fold(s), marks = [];
    words.forEach(function (w) { var i = fs.indexOf(w); while (i >= 0) { marks.push([i, i + w.length]); i = fs.indexOf(w, i + w.length); } });
    marks.sort(function (a, b) { return b[0] - a[0]; });
    // mark from the end so the earlier positions stay right (on the raw text, then escaped)
    var raw = s, last = Infinity;
    marks.forEach(function (m) { if (m[1] <= last) { raw = raw.slice(0, m[0]) + '\u0001' + raw.slice(m[0], m[1]) + '\u0002' + raw.slice(m[1]); last = m[0]; } });
    out = esc(raw).replace(/\u0001/g, '<mark>').replace(/\u0002/g, '</mark>');
    return (from > 0 ? '… ' : '') + out + (from + 240 < text.length ? ' …' : '');
  }
  function run() {
    var words = fold(q.value).split(/[^\p{L}\p{N}_.\-/]+/u).filter(function (w) { return w.length > 1; });
    list.innerHTML = '';
    if (!words.length) { state.textContent = 'Type a few words: every page with all of them is listed, the best first.'; return; }
    var hits = [];
    pages.forEach(function (p) {
      var t = fold(p.t), x = p._x || (p._x = fold(p.x)), hs = p._h || (p._h = p.h.map(function (h) { return fold(h[1]); }));
      var score = 0, ok = true, best = null;
      words.forEach(function (w) {
        var s = 0;
        if (t.indexOf(w) >= 0) s += 40;
        hs.forEach(function (h, i) { if (h.indexOf(w) >= 0) { s += 12; if (!best) best = p.h[i][0]; } });
        s += count(x, w);
        if (!s) ok = false;
        score += s;
      });
      if (ok) hits.push({ p: p, s: score, a: best });
    });
    hits.sort(function (a, b) { return b.s - a.s; });
    state.textContent = hits.length ? (hits.length === 1 ? 'One page.' : hits.length + ' pages.') : 'No page has all of these words.';
    hits.slice(0, 60).forEach(function (h) {
      var li = document.createElement('li');
      li.innerHTML = '<a href="' + esc(base + h.p.u + (h.a ? '#' + h.a : '')) + '">' + esc(h.p.t) + '</a> <span class="where">' + esc(h.p.c) + '</span>' +
        '<div class="snip">' + snippet(h.p.x, words) + '</div>';
      list.appendChild(li);
    });
  }
  var params = new URLSearchParams(location.search);
  q.value = params.get('q') || '';
  var side = document.querySelector('.side-head input');
  if (side) side.value = q.value;
  fetch(base + 'search.json').then(function (r) { return r.json(); }).then(function (j) {
    pages = j; run();
    var t = null;
    q.addEventListener('input', function () {
      clearTimeout(t);
      t = setTimeout(function () { history.replaceState(null, '', '?q=' + encodeURIComponent(q.value)); run(); }, 150);
    });
  }, function () { state.textContent = 'The search list did not load.'; });
})();
