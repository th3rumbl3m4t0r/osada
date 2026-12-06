/* osada's looks (Round 49). Every page of osada (the files' pages, static1/; the portal, chat,
   calendar and admin, static/) loads this in <head>, after x11.js, so the look is there before
   the first paint. Two built-in looks:
     x11     the default: one line of menus at the top, sharp corners, no motion (x11.css)
     modern  a menu at the left with an icon for everything; the arrow at its top narrows it to
             the icons and back; groups (admin) open in place, or beside it when narrow; soft
             corners and motion (skin.css)
   and the themes people make (themes.rs): a style sheet of their own over one of the two.
   The look is a setting of the account (/api/me: skin; prefs skin_mode, sidebar); this browser
   keeps a copy (localStorage osada.skin) to paint the right look at once, and follows the
   account when the page learns it (OsadaSkin.fromMe). Night / day and the accent stay x11.js's.
   The modern look reshapes the page's own header (#topbar: #nav, #who, the language and the
   x11 controls) into the left menu, so every page that draws the header gets it, unchanged.
   For theme makers: html.skin-x11 / html.skin-modern, html.sb-narrow, data-ic="<icon>" on each
   menu entry, html[data-skin]; the wiki's "Themes" page says the rest. */
(function () {
  'use strict';
  var KEY = 'osada.skin';
  var BASES = ['x11', 'modern'];
  var root = document.documentElement;
  var st = load();
  var preview = null;

  function load() {
    var s = null;
    try { s = JSON.parse(localStorage.getItem(KEY)); } catch (e) { /* none */ }
    s = s || {};
    return {
      skin: typeof s.skin === 'string' ? s.skin : 'x11',
      base: BASES.indexOf(s.base) >= 0 ? s.base : 'x11',
      css: typeof s.css === 'string' && /^\/api\/themes\/\d+\.css\?v=\d+$/.test(s.css) ? s.css : null,
      mode: ['night', 'day', 'auto'].indexOf(s.mode) >= 0 ? s.mode : null,
      sidebar: s.sidebar === 'narrow' ? 'narrow' : 'wide'
    };
  }
  function save() { try { localStorage.setItem(KEY, JSON.stringify(st)); } catch (e) { /* private mode */ } }
  function tr(s) { return typeof window.tx === 'function' ? window.tx(s) : s; }
  function signedIn() { return !(document.body && document.body.classList.contains('anon')); }
  function pref(name, value) {
    if (!signedIn()) return;
    try {
      fetch('/api/me/prefs', { method: 'PUT', credentials: 'same-origin', headers: { 'x-shelf': '1', 'content-type': 'application/json' },
        body: JSON.stringify({ name: name, value: value }) }).catch(function () { /* kept here meanwhile */ });
    } catch (e) { /* old browser */ }
  }

  /* ---- the look ---- */
  function base() { return preview ? preview.base : st.base; }

  function sheet() {
    var old = document.getElementById('osada-theme');
    var href = preview ? null : st.css;
    if (!href) { if (old) old.remove(); return; }
    if (old && old.getAttribute('href') === href) return;
    var l = document.createElement('link');
    l.rel = 'stylesheet'; l.id = 'osada-theme'; l.href = href;
    // the old sheet goes when the new one is there: no flash between them
    if (old) { l.onload = l.onerror = function () { old.remove(); }; old.id = ''; old.after(l); }
    else (document.head || root).appendChild(l);
  }

  function previewSheet() {
    var el = document.getElementById('osada-theme-preview');
    if (!preview) { if (el) el.remove(); return; }
    if (!el) { el = document.createElement('style'); el.id = 'osada-theme-preview'; (document.head || root).appendChild(el); }
    el.textContent = preview.css || '';
  }

  var mq = window.matchMedia ? window.matchMedia('(prefers-color-scheme: light)') : null;
  function followDevice() {
    if (st.mode !== 'auto' || !window.X11) return;
    var want = mq && mq.matches ? 'day' : 'night';
    if (window.X11.get().theme !== want) window.X11.set({ theme: want });
  }
  if (mq) { if (mq.addEventListener) mq.addEventListener('change', followDevice); else if (mq.addListener) mq.addListener(followDevice); }

  var animT = 0;
  function apply(anim) {
    if (anim) {
      root.classList.add('skin-anim');
      clearTimeout(animT);
      animT = setTimeout(function () { root.classList.remove('skin-anim'); }, 500);
    }
    var b = base();
    BASES.forEach(function (x) { root.classList.toggle('skin-' + x, b === x); });
    root.classList.toggle('sb-narrow', b === 'modern' && st.sidebar === 'narrow');
    if (b !== 'modern') root.classList.remove('sb-open');
    root.setAttribute('data-skin', preview ? 'preview' : st.skin);
    sheet();
    previewSheet();
    followDevice();
    if (document.body) shell();
    try { document.dispatchEvent(new CustomEvent('osada-skin', { detail: get() })); } catch (e) { /* old browser */ }
  }

  function get() { return { skin: st.skin, base: st.base, css: st.css, mode: st.mode, sidebar: st.sidebar }; }

  /* ---- the modern look's menu: the page's header, reshaped ---- */
  var ICON_BY_PATH = {
    files: 'files', view: 'files', edit: 'files', version: 'files', search: 'search', shared: 'shared', links: 'links',
    wiki: 'wiki', pictures: 'pictures', chat: 'chat', calendar: 'calendar', contacts: 'contacts', settings: 'settings',
    account: 'account', apptab: 'app', proxy: 'app', admin: 'admin', 'osada-admin': 'admin', login: 'account'
  };

  function iconOf(el) {
    if (el.tagName === 'BUTTON') return 'logout';
    var cls = ' ' + (el.className || '') + ' ';
    if (cls.indexOf(' portal ') >= 0) return 'home';
    if (cls.indexOf(' admin ') >= 0) return 'admin';
    if (el.target === '_blank' || (el.origin && el.origin !== location.origin)) {
      return /mail/i.test((el.textContent || '') + ' ' + (el.getAttribute('data-sec') || '')) ? 'mail' : 'ext';
    }
    var m = /^\/([a-z-]+)/.exec(el.pathname || '');
    return (m && ICON_BY_PATH[m[1]]) || (el.pathname === '/' ? 'home' : 'app');
  }

  function adminTabs() {
    var t = null;
    try { t = JSON.parse(localStorage.getItem('osada.admin-tabs')); } catch (e) { /* none */ }
    return Array.isArray(t) ? t.filter(function (x) { return Array.isArray(x) && /^[a-z]+$/.test(x[0]); }) : [];
  }

  function el(tag, attrs, text) {
    var e = document.createElement(tag);
    for (var k in attrs) if (attrs[k] != null) e.setAttribute(k, attrs[k]);
    if (text != null) e.textContent = text;
    return e;
  }

  function adminGroup(nav) {
    var a = nav.querySelector('a[data-ic="admin"]');
    var tabs = adminTabs();
    var fold = nav.querySelector('.sb-fold'), sub = nav.querySelector('.sb-sub');
    if (!a || !tabs.length) {
      if (fold) fold.remove();
      if (sub) sub.remove();
      root.classList.remove('sb-admin');
      return;
    }
    root.classList.add('sb-admin');
    var key = tabs.map(function (t) { return t[0]; }).join(',');
    if (!sub || sub.getAttribute('data-tabs') !== key || sub.previousElementSibling !== fold || fold.previousElementSibling !== a) {
      if (fold) fold.remove();
      if (sub) sub.remove();
      fold = el('button', { type: 'button', class: 'sb-fold', 'aria-expanded': 'false' });
      sub = el('div', { class: 'sb-sub', 'data-tabs': key, role: 'group' });
      tabs.forEach(function (t) {
        // data-go: the portal's and admin pages' own way between pages (static/app.js); the
        // files' pages have no such thing, there it is a plain link
        sub.appendChild(el('a', { href: '/admin/' + t[0], 'data-go': '', 'data-tab': t[0] }, t[1] || t[0]));
      });
      fold.addEventListener('click', function () {
        var open = fold.getAttribute('aria-expanded') !== 'true';
        try { localStorage.setItem('osada.sb-admin', open ? '1' : '0'); } catch (e) { /* none */ }
        setOpen(fold, sub, open);
      });
      sub.classList.add('sb-still');
      a.after(fold, sub);
      flyout(a, sub);
      (window.requestAnimationFrame || setTimeout)(function () { (window.requestAnimationFrame || setTimeout)(function () { sub.classList.remove('sb-still'); }); });
    }
    sub.setAttribute('data-title', (a.textContent || '').trim());
    var here = location.pathname.indexOf('/admin') === 0;
    var tab = here ? (location.pathname.split('/')[2] || tabs[0][0]) : '';
    var group = { groups: 'users', ous: 'idp', chain: 'query' }[tab] || tab;
    for (var i = 0; i < sub.children.length; i++) sub.children[i].classList.toggle('on', sub.children[i].getAttribute('data-tab') === group);
    var kept = null;
    try { kept = localStorage.getItem('osada.sb-admin'); } catch (e) { /* none */ }
    setOpen(fold, sub, kept === '1' || (kept !== '0' && here));
    fold.title = tr('admin');
    fold.setAttribute('aria-label', tr('admin'));
  }

  /* narrowed: a group's entries beside the menu while the pointer (or the keyboard) is on it */
  function flyout(a, sub) {
    var t = 0;
    function show() {
      if (!root.classList.contains('sb-narrow')) return;
      clearTimeout(t);
      var r = a.getBoundingClientRect();
      sub.style.setProperty('--fly-top', Math.max(8, Math.min(r.top - 34, window.innerHeight - sub.scrollHeight - 16)) + 'px');
      sub.classList.add('fly');
    }
    function hide() { clearTimeout(t); t = setTimeout(function () { sub.classList.remove('fly'); }, 180); }
    [a, sub].forEach(function (x) {
      x.addEventListener('mouseenter', show);
      x.addEventListener('mouseleave', hide);
      x.addEventListener('focusin', show);
      x.addEventListener('focusout', hide);
    });
    sub.addEventListener('click', function () { sub.classList.remove('fly'); });
  }

  function setOpen(fold, sub, open) {
    fold.setAttribute('aria-expanded', open ? 'true' : 'false');
    sub.classList.toggle('open', open);
    // the height it opens to, for its motion
    sub.style.setProperty('--sub-h', sub.scrollHeight + 'px');
  }

  /* the menu as the last page had it, shown by the next page until it draws its own (Round 49b:
     no empty menu, no flicker, between pages that load anew) */
  var GHOST = 'osada.sb-ghost', ghosting = false, lastGhost = '';
  function keepGhost(nav, who) {
    var v = JSON.stringify([nav.innerHTML, who ? who.innerHTML : '']);
    if (v === lastGhost) return;
    lastGhost = v;
    try { sessionStorage.setItem(GHOST, v); } catch (e) { /* none */ }
  }
  function showGhost() {
    if (base() !== 'modern' || /^\/(signin|login)$/.test(location.pathname)) return;
    var nav = document.getElementById('nav'), who = document.getElementById('who'), g = null;
    if (!nav || nav.querySelector('a[data-ic]:not(.portal)')) return;
    try { g = JSON.parse(sessionStorage.getItem(GHOST)); } catch (e) { /* none */ }
    if (!Array.isArray(g)) return;
    ghosting = true;
    nav.innerHTML = g[0];
    if (who && !who.children.length) who.innerHTML = g[1];
    // where one is now, not where the last page was
    var marks = nav.querySelectorAll('a.on, .sb-sub a.on');
    for (var i = 0; i < marks.length; i++) marks[i].classList.remove('on');
    var best = null, len = 0, links = nav.querySelectorAll('#nav > a');
    for (var j = 0; j < links.length; j++) {
      var p = links[j].pathname || '';
      if (p.length > 1 && location.pathname.indexOf(p.replace(/\/$/, '')) === 0 && p.length > len) { best = links[j]; len = p.length; }
    }
    if (best) best.classList.add('on');
    // its buttons (log out) do nothing until the page draws its own
    var bs = (who || nav).querySelectorAll('button');
    for (var k = 0; k < bs.length; k++) bs[k].disabled = true;
    ghosting = false;
  }

  var tagging = false;
  function tag() {
    if (tagging) return;
    tagging = true;
    try {
      var bar = document.querySelector('#topbar .bar');
      if (!bar) return;
      var items = bar.querySelectorAll('#nav > a, #who > a, #who > button, a.brand');
      for (var i = 0; i < items.length; i++) {
        var it = items[i];
        var ic = it.classList.contains('brand') ? 'home' : iconOf(it);
        if (it.getAttribute('data-ic') !== ic) it.setAttribute('data-ic', ic);
        var label = (it.textContent || '').trim();
        if (label && it.getAttribute('aria-label') !== label) it.setAttribute('aria-label', label);
        if (label && !it.title) it.title = label;
      }
      var nav = bar.querySelector('#nav');
      // signed out: the modern look keeps only the controls, at the top right. Only on the sign-in
      // pages: elsewhere the menu keeps its place while the page learns who is there (no jump)
      var seen = null;
      try { seen = sessionStorage.getItem(GHOST); } catch (e) { /* none */ }
      var out = /^\/(signin|login)$/.test(location.pathname) || (!seen && !(nav && nav.querySelector('a')));
      root.classList.toggle('sb-empty', out);
      if (out) { try { sessionStorage.removeItem(GHOST); } catch (e) { /* none */ } }
      else if (!ghosting && nav && nav.querySelector('a[data-ic]:not(.portal)')) keepGhost(nav, bar.querySelector('#who'));
      if (nav && base() === 'modern') adminGroup(nav);
      else if (nav) { var f = nav.querySelector('.sb-fold'), s = nav.querySelector('.sb-sub'); if (f) f.remove(); if (s) s.remove(); root.classList.remove('sb-admin'); }
      chrome(bar);
    } finally { tagging = false; }
  }

  function chrome(bar) {
    var modern = base() === 'modern';
    var t = bar.querySelector('.sb-toggle');
    if (modern && !t) {
      t = el('button', { type: 'button', class: 'sb-toggle' });
      t.innerHTML = '<span class="sb-arrow" aria-hidden="true"></span>';
      t.addEventListener('click', function () {
        st.sidebar = st.sidebar === 'narrow' ? 'wide' : 'narrow';
        save(); apply(false); pref('sidebar', st.sidebar);
      });
      bar.insertBefore(t, bar.firstChild);
    } else if (!modern && t) t.remove();
    if (t) {
      var w = tr(st.sidebar === 'narrow' ? 'widen the menu' : 'narrow the menu');
      t.title = w; t.setAttribute('aria-label', w);
      t.setAttribute('aria-expanded', st.sidebar === 'narrow' ? 'false' : 'true');
    }
    var m = bar.querySelector('.sb-mode');
    if (modern && !m) {
      m = el('button', { type: 'button', class: 'sb-mode' });
      m.addEventListener('click', function () {
        var now = window.X11 ? window.X11.get().theme : 'night';
        setMode(now === 'night' ? 'day' : 'night');
      });
      var ctl = bar.querySelector('[data-x11-controls]');
      bar.insertBefore(m, ctl || null);
    } else if (!modern && m) m.remove();
    if (m) {
      var cur = window.X11 ? window.X11.get().theme : 'night';
      m.setAttribute('data-ic', cur === 'night' ? 'night' : 'day');
      var l = tr(cur === 'night' ? 'night' : 'day');
      if (m.textContent !== l) m.textContent = l;
      m.title = tr('toggle night / day'); m.setAttribute('aria-label', tr('toggle night / day'));
    }
    // phones: the menu comes in from the left
    var bg = document.querySelector('.sb-burger');
    if (modern && !bg && document.body) {
      bg = el('button', { type: 'button', class: 'sb-burger', 'aria-label': tr('menu'), title: tr('menu') });
      bg.addEventListener('click', function () { root.classList.toggle('sb-open'); });
      var sc = el('div', { class: 'sb-scrim' });
      sc.addEventListener('click', function () { root.classList.remove('sb-open'); });
      document.body.append(bg, sc);
    } else if (!modern && bg) {
      bg.remove();
      var s2 = document.querySelector('.sb-scrim');
      if (s2) s2.remove();
    }
  }

  var observing = false;
  function shell() {
    var top = document.getElementById('topbar');
    if (!top) return;
    tag();
    if (!observing && window.MutationObserver) {
      observing = true;
      // in the observer's turn, before the next paint: a redrawn header never shows without its icons
      new MutationObserver(function () { if (!tagging) tag(); }).observe(top, { childList: true, subtree: true, characterData: true });
    }
  }

  function setMode(m) {
    st.mode = m;
    save();
    if (m !== 'auto' && window.X11) window.X11.set({ theme: m });
    apply(true);
    pref('skin_mode', m);
  }

  /* ---- start ---- */
  apply(false);
  function ready() {
    showGhost();
    shell();
    // a link in the narrow menu or on a phone: the drawer closes, the page moves on
    document.addEventListener('click', function (e) {
      var a = e.target.closest && e.target.closest('#topbar a');
      if (a) root.classList.remove('sb-open');
    });
    document.addEventListener('x11-theme', function () { var b = document.querySelector('#topbar .bar'); if (b) chrome(b); });
    document.addEventListener('osada-admin-tabs', tag);
    window.addEventListener('popstate', function () { setTimeout(tag, 0); });
    // the motion starts after the first paint: nothing slides in on load
    setTimeout(function () { root.classList.add('skin-ready'); }, 60);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', ready);
  else ready();

  // another tab changed it: follow along
  window.addEventListener('storage', function (e) {
    if (e.key === KEY) { st = load(); apply(true); }
    if (e.key === 'osada.admin-tabs') tag();
  });

  window.OsadaSkin = {
    get: get,
    BASES: BASES,
    /* what the account says (/api/me: skin {skin, base, css}; prefs skin_mode, sidebar) */
    fromMe: function (me) {
      if (!me || !me.skin) return;
      var p = me.prefs || {};
      var n = {
        skin: me.skin.skin || 'x11',
        base: BASES.indexOf(me.skin.base) >= 0 ? me.skin.base : 'x11',
        css: me.skin.css || null,
        mode: ['night', 'day', 'auto'].indexOf(p.skin_mode) >= 0 ? p.skin_mode : null,
        sidebar: p.sidebar === 'narrow' ? 'narrow' : 'wide'
      };
      var changed = JSON.stringify(n) !== JSON.stringify(st);
      st = n;
      save();
      if (changed) apply(true);
      else followDevice();
    },
    setMode: setMode,
    /* a theme being written: its base and sheet on this page only, until end() */
    preview: function (b, css) { preview = { base: BASES.indexOf(b) >= 0 ? b : 'x11', css: String(css || '') }; apply(false); },
    end: function () { if (preview) { preview = null; apply(true); } },
    refresh: tag
  };
})();
