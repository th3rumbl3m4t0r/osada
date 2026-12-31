/* The settings page: the look, password, storage, phones, API keys. Part settings (util.js): loaded when the page opens, it
   uses the app's helpers (app.js, util.js) as globals. */
'use strict';

part('settings', ({ keyRows, mountDialog }) => {

/* ---- settings: phones ----
   Phones paired for folder sync, which only puts files into the home. Inside the
   android app, window.OsadaApp also runs this phone's side: pairing, the folders
   and where they go, and the last run's outcome; the app calls osadaAppEvent(). */
function phonesWin(devices, again) {
  const app = window.OsadaApp;
  let info = app ? JSON.parse(app.info()) : null;
  const rows = devices.map(d => h('tr', {},
    h('td', {}, d.name, info && info.paired && d.id === info.device_id ? h('span', { class: 'dim', text: ' (' + tx('this phone') + ')' }) : null),
    h('td', { class: 'dim', text: tx('paired {date}', { date: fmtDate(d.created) }) }),
    h('td', { class: 'dim', text: tx('seen {time}', { time: fmtTime(d.last_seen) }) }),
    h('td', { text: txn(d.files, '{n} file put', '{n} files put') }),
    h('td', { class: 'act' }, btn(tx('remove'), tx('the phone stops syncing; the files it put stay'), async () => {
      if (!(await confirmBox(tx('remove phone'), tx('remove {name}? it stops syncing; the files it put stay.', { name: d.name }), tx('remove'), true))) return;
      api('DELETE', '/api/devices/' + d.id).then(() => { if (info && d.id === info.device_id) app.unpair(); again(); }, fail);
    }, 'danger'))));
  const body = [rows.length ? h('table', { class: 'x11' }, h('tbody', {}, rows)) : null];
  if (!app) {
    const url = 'http://' + location.hostname + ':88/';
    body.push(h('p', { class: 'dim' }, tx('the osada app for android puts phone folders (camera, screenshots, ...) here, one way. install it') + ' ',
      S.me.remote ? tx('from port 88 of this server, at home') : h('a', { href: url, text: url }), ' ' + tx('(Obtainium can keep it up to date from there), then pair the phone here, in the app.')));
    return { el: win(tx('phones'), body) };
  }
  if (!info.paired) {
    body.push(h('p', { class: 'dim', text: tx('pairing gives this phone a key of its own; it can only put files into your home, never change or remove what somebody else put there.') }),
      h('div', { class: 'row' }, btn(tx('pair this phone'), null, () => api('POST', '/api/devices', { name: info.model })
        .then(r => { app.pair(r.token, r.username, r.name, r.id); again(); }, fail), 'primary')));
    return { el: win(tx('phones'), body) };
  }

  const folders = h('div'), status = h('p', { class: 'dim' });
  const wifi = h('input', { type: 'checkbox', checked: info.wifi_only, onchange: () => app.setWifiOnly(wifi.checked) });
  const refused = f => dialog({
    title: tx('refused in {name}', { name: f.name }),
    body: [h('p', { class: 'dim', text: tx('osada keeps these as they are there; they are tried again when they change on the phone, or now.') }),
      h('table', { class: 'x11' }, h('tbody', {}, f.problems.map(p => h('tr', {}, h('td', { text: p.path }), h('td', { class: 'dim', text: p.why })))))],
    buttons: [{ label: tx('close'), value: null }, { label: tx('try again'), primary: true, value: true }],
  }).then(v => { if (v) { app.retry(f.id); toast(tx('tried again at the next sync')); show(); } });
  const dest = (f, label) => ask(tx('sync {name}', { name: f.name }), tx('into this folder of your home'), f.dest, label);
  let shown = '';
  function show() {
    info = JSON.parse(app.info());
    const st = info.status;
    status.textContent = st.running || info.running ? tx('syncing:') + ' ' + (st.text || '')
      : st.finished ? tx('last sync {time}', { time: fmtTime(st.finished / 1000) }) + ', ' + (st.sent ? txn(st.sent, '{n} file put', '{n} files put') : tx('nothing new')) + (st.error ? '. ' + st.error : '')
      : tx('not synced yet');
    const key = JSON.stringify(info.folders);
    if (key === shown) return;
    shown = key;
    add(clear(folders), info.folders.length ? h('table', { class: 'x11' }, h('tbody', {}, info.folders.map(f => h('tr', {},
      h('td', { text: f.name }),
      h('td', { class: 'dim', text: '→ ' + f.dest }),
      h('td', { text: f.local >= 0 ? tx('{sent} of {local} put', f) : tx('{sent} put', f) }),
      h('td', { class: 'act' },
        f.refused ? btn(tx('{refused} refused', f), tx('files osada did not take'), () => refused(f)) : null,
        btn(tx('change'), tx('where the files go'), () => dest(f, tx('save')).then(v => { if (v !== null) { app.setDest(f.id, v); show(); } })),
        btn(tx('remove'), tx('stop syncing this folder; nothing is removed'), () => { app.removeFolder(f.id); show(); }, 'danger'))))))
      : h('p', { class: 'dim', text: tx('no folders yet: add one, like DCIM/Camera or Pictures/Screenshots.') }));
  }
  window.osadaAppEvent = (what, id) => {
    show();
    const f = what === 'picked' && info.folders.find(x => x.id === id);
    if (f) dest(f, tx('add')).then(v => {
      if (v === null) app.removeFolder(f.id);
      else { app.setDest(f.id, v); toast(tx('{name} syncs within the hour, or now with sync now', { name: f.name })); }
      show();
    });
  };
  show();
  const poll = setInterval(show, 2000);
  body.push(folders, status,
    h('div', { class: 'row' },
      btn(tx('add folder'), null, () => app.addFolder(), 'primary'),
      btn(tx('sync now'), tx('uses any network'), () => { app.syncNow(); setTimeout(show, 300); }),
      h('label', { class: 'chk' }, wifi, ' ' + tx('sync by itself only on Wi-Fi')),
      btn(tx('unpair'), tx('this phone stops syncing; the files it put stay'), async () => {
        if (!(await confirmBox(tx('unpair'), tx('unpair this phone? it stops syncing; the files it put stay.'), tx('unpair'), true))) return;
        app.unpair();
        setTimeout(again, 500);
      }, 'danger')),
    h('p', { class: 'dim', text: tx('one way: new and changed files go to osada, by themselves every hour and soon after a new picture or video. nothing is ever removed, and what was changed on osada is not overwritten.') }));
  return { el: win(tx('phones'), body), destroy: () => { clearInterval(poll); window.osadaAppEvent = null; } };
}

/* ---- settings: the desktop app and WebDAV (Round 40) ----
   A password each for a program or computer that reaches the files over WebDAV (GNOME Files,
   Dolphin, Windows, macOS, LibreOffice) and for osada desktop, which makes its own when it is paired.
   Shown once; removing one ends it at once and nothing else. */
function davWin(dav, again) {
  const host = location.host;
  const addr = { files: 'davs://' + dav.user + '@' + host + dav.dav, web: location.protocol + '//' + host + dav.dav };
  const rows = dav.passwords.map(p => h('tr', {},
    h('td', { text: p.name }),
    h('td', { class: 'dim', text: tx('made {date}', { date: fmtDate(p.created) }) }),
    h('td', { class: 'dim', text: p.last_used ? tx('used {time}', { time: fmtTime(p.last_used) }) : tx('never used') }),
    h('td', { class: 'act' }, btn(tx('remove'), tx('what uses it is signed out at once'), async () => {
      if (!(await confirmBox(tx('remove password'), tx('remove {name}? what uses it is signed out at once.', { name: p.name }), tx('remove'), true))) return;
      api('DELETE', '/api/account/dav-passwords/' + p.id).then(again, fail);
    }, 'danger'))));
  const make = async () => {
    const name = h('input', { type: 'text', class: 'wide', value: '', placeholder: tx('e.g. Files on my laptop') });
    const v = await dialog({ title: tx('a password for a program'), body: [h('label', { class: 'lbl', text: tx('what it is for') }), name],
      buttons: [{ label: tx('cancel'), value: null }, { label: tx('make'), primary: true, value: () => name.value.trim() || 'WebDAV' }] });
    if (!v) return;
    const r = await api('POST', '/api/account/dav-passwords', { name: v }).catch(fail);
    if (!r) return;
    const pw = h('input', { type: 'text', class: 'wide mono', value: r.password, readonly: true });
    await dialog({ title: tx('the password for {name}', { name: r.name }), body: [
      h('p', { text: tx('it is shown only now. give it to the program with your username, {user}.', { user: r.user }) }), pw,
      h('div', { class: 'row' }, btn(tx('copy'), null, () => copyText(r.password).then(ok => toast(ok ? tx('copied') : tx('copy it by hand'))))),
      h('p', { class: 'dim', text: tx('address for GNOME Files and Dolphin: {a}', { a: addr.files }) }),
      h('p', { class: 'dim', text: tx('address for Windows, macOS and other programs: {a}', { a: addr.web }) })],
      buttons: [{ label: tx('done'), primary: true, value: true }], select: el => el.select && el.select() });
    again();
  };
  const desk = window.OsadaDesktop;
  return win(tx('desktop app and WebDAV'), [
    h('p', { class: 'dim', text: tx('your files in a file manager or a program, over WebDAV: {a} (Files, Dolphin) or {b}. sign in with your username and a password made here, never your osada password.', { a: addr.files, b: addr.web }) }),
    desk ? h('p', { text: tx('this window is osada desktop: it made a password of its own when it was paired, and opens files as its settings say.') }) : null,
    rows.length ? h('table', { class: 'x11' }, h('tbody', {}, rows)) : h('p', { class: 'dim', text: tx('no passwords yet.') }),
    h('div', { class: 'row' }, btn(tx('make a password'), null, make, 'primary'),
      desk && desk.settings ? btn(tx('osada desktop settings'), tx('where files open, on this computer'), () => desk.settings()) : null)]);
}

/* ---- settings: the look (Round 49) ----
   x11, modern, or a theme: one's own or one shared with everyone here (themes.rs). Kept with the
   account (prefs skin, skin_mode); skin.js paints it. A theme is a style sheet over x11 or modern,
   written here with the page showing it as it is typed; the wiki's "Themes" page says how. */
const SKIN_ABOUT = {
  x11: () => tx('menus in a line at the top, monospaced, sharp corners, no motion'),
  modern: () => tx('a menu at the left with an icon for everything, narrowed to the icons by its arrow; soft corners and motion'),
};

function themeTemplate(base) {
  const b = base === 'x11' ? 'skin-x11' : 'skin-modern';
  return `/* A theme for osada, over the ${base} look. Every rule starts with html.${b}, so that it wins
   over the look's own (the theme is loaded after it). See the wiki: Using osada → Themes. */

/* night */
html.${b}.theme-night {
  --bg: #10141a;        /* the page */
  --panel: #171c23;     /* windows, the menu */
  --panel-2: #1e242d;   /* fields, buttons */
  --fg: #e8ebf0;        /* text */
  --fg-dim: #8e98a7;    /* quieter text */
  --border: #29313c;
${base === 'x11' ? '  --titlebar: #0c0f13;   /* window titles, the status line */\n' : '  --sb-bg: #12161c;     /* the menu at the left */\n'}}

/* day */
html.${b}.theme-day {
  --bg: #f4f5f7;
  --panel: #ffffff;
  --panel-2: #f2f4f7;
  --fg: #1b2028;
  --fg-dim: #5d6878;
  --border: #dfe3e9;
${base === 'x11' ? '  --titlebar: #e4e8ee;\n' : '  --sb-bg: #ffffff;\n'}}
${base === 'x11' ? '' : `
/* shapes and the menu */
html.${b} {
  --radius: 12px;       /* windows */
  --radius-s: 8px;      /* buttons, fields, menu entries */
  --sb-w: 248px;        /* the menu, open */
}
`}
/* the accent is everyone's own (settings → look); to give the theme one:
html.${b} { --accent: #2f7fe0 !important; } */

/* an icon of your own (24×24, as a data: URL; nothing from elsewhere):
html.${b} [data-ic="files"] { --ic: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'%3E%3Ccircle cx='12' cy='12' r='8'/%3E%3C/svg%3E"); } */
`;
}

/* a theme written here: its name, its look underneath, shared or not, the sheet; the page shows
   it while it is written */
function themeDialog(t, again) {
  const name = h('input', { type: 'text', value: t ? t.name : '', maxlength: 60, placeholder: tx('my theme') });
  const base = h('select', {}, ['modern', 'x11'].map(b => h('option', { value: b, text: b, selected: (t ? t.base : 'modern') === b })));
  const shared = h('input', { type: 'checkbox', checked: !!(t && t.shared) });
  const css = h('textarea', { rows: 18, spellcheck: false, class: 'theme-css', wrap: 'off' });
  css.value = t ? t.css : themeTemplate('modern');
  const live = h('input', { type: 'checkbox', checked: true });
  let timer = 0;
  const show = () => { clearTimeout(timer); timer = setTimeout(() => { if (live.checked) OsadaSkin.preview(base.value, css.value); else OsadaSkin.end(); }, 250); };
  css.addEventListener('input', show);
  live.addEventListener('change', show);
  base.addEventListener('change', () => {
    // the template follows the look underneath while nothing was written in it yet
    if (!t && /^\/\* A theme for osada, over the (x11|modern) look/.test(css.value) && css.value === themeTemplate(base.value === 'x11' ? 'modern' : 'x11')) css.value = themeTemplate(base.value);
    show();
  });
  show();
  return dialog({
    title: t ? tx('theme {name}', { name: t.name }) : tx('new theme'),
    wide: true,
    body: [h('div', { class: 'form3' }, field(tx('name'), name), field(tx('over the look'), base),
        h('label', { class: 'chk block', title: tx('everyone on this instance may then use it, or take a copy') }, shared, ' ', tx('share with everyone here'))),
      field(tx('style sheet'), css),
      h('div', { class: 'row' }, h('label', { class: 'chk' }, live, ' ', tx('show it on this page while writing')),
        h('span', { class: 'dim small', text: tx('no @import; url() only with data:') })),
      h('p', { class: 'dim small' }, tx('the variables, the classes and the icons a theme may change:') + ' ',
        h('a', { href: 'https://wiki.th3rumbl3.com/using/themes.html', target: '_blank', rel: 'noopener', text: tx('the wiki\'s Themes page') }))],
    opened: w => w.parentElement.classList.add('dlg-light'),
    buttons: [{ label: tx('cancel'), value: null }, { label: t ? tx('save') : tx('make it'), primary: true, value: () => ({ name: name.value, base: base.value, css: css.value, shared: shared.checked }) }],
    check: async v => {
      try {
        const r = t ? await api('PUT', '/api/themes/' + t.id, v) : await api('POST', '/api/themes', v);
        t = Object.assign({}, t || {}, r);
        return null;
      } catch (e) { return e.message; }
    },
  }).then(async v => {
    clearTimeout(timer);
    OsadaSkin.end();
    if (!v) return;
    // in use here: the account's look is learnt again, the new sheet with it
    if (S.me && S.me.skin && S.me.skin.skin === 't' + t.id) await relook();
    toast(tx('theme {name} saved', { name: t.name }));
    again();
  });
}

async function relook() {
  S.me = await api('GET', '/api/me');
  OsadaSkin.fromMe(S.me);
}

async function useSkin(v) {
  await setPref('skin', v);
  await relook();
}

function lookWin(themes, again) {
  const cur = (S.me.skin && S.me.skin.skin) || 'x11';
  const card = (v, title, about, extra) => {
    const b = h('button', { type: 'button', class: 'look-card' + (cur === v ? ' on' : ''), 'aria-pressed': cur === v ? 'true' : 'false',
      onclick: () => useSkin(v).then(again, fail) },
      h('span', { class: 'look-pic look-' + (extra && extra.base || v) }, h('i'), h('b'), h('b'), h('b')),
      h('span', { class: 'look-name', text: title }),
      h('span', { class: 'look-about dim', text: about }));
    return b;
  };
  const cards = h('div', { class: 'look-cards' },
    card('x11', 'x11', SKIN_ABOUT.x11()),
    card('modern', 'modern', SKIN_ABOUT.modern()),
    ...themes.mine.concat(themes.shared).map(t => card(t.skin, t.name,
      (t.mine ? tx('yours') : tx('by {user}', { user: t.owner })) + ' · ' + tx('over {base}', { base: t.base }), { base: t.base })));
  const mode = (S.me.prefs && S.me.prefs.skin_mode) || (window.X11 ? X11.get().theme : 'night');
  const modes = h('div', { class: 'seg' }, [['night', tx('night')], ['day', tx('day')], ['auto', tx('as the device')]].map(([m, label]) =>
    h('button', { type: 'button', class: mode === m ? 'primary' : null, text: label, onclick: () => { OsadaSkin.setMode(m); S.me.prefs = Object.assign({}, S.me.prefs, { skin_mode: m }); again(); } })));
  const accent = h('input', { type: 'color', value: window.X11 ? X11.get().accent : '#3b8a3e', title: tx('accent colour') });
  accent.addEventListener('input', () => X11.set({ accent: accent.value }));
  const remove = t => async () => {
    if (!(await confirmBox(tx('remove theme'), t.mine ? tx('remove your theme {name}? whoever uses it goes back to x11.', { name: t.name }) : tx('remove {user}\'s theme {name} for everyone? whoever uses it goes back to x11.', { name: t.name, user: t.owner }), tx('remove'), true))) return;
    try { await api('DELETE', '/api/themes/' + t.id); if (cur === t.skin) await relook(); again(); } catch (e) { fail(e); }
  };
  const copy = t => async () => {
    try {
      const full = await api('GET', '/api/themes/' + t.id);
      const n = await api('POST', '/api/themes', { name: tx('{name} (copy)', { name: t.name }).slice(0, 60), base: full.base, css: full.css, shared: false });
      themeDialog(Object.assign(n, { css: full.css }), again);
    } catch (e) { fail(e); }
  };
  const edit = t => async () => { try { themeDialog(await api('GET', '/api/themes/' + t.id), again); } catch (e) { fail(e); } };
  const rows = themes.mine.concat(themes.shared).map(t => h('tr', {},
    h('td', {}, h('b', { text: t.name })),
    h('td', { class: 'dim', text: t.mine ? tx('yours') : tx('by {user}', { user: t.owner }) }),
    h('td', { class: 'dim', text: tx('over {base}', { base: t.base }) }),
    h('td', { class: 'dim', text: t.shared ? tx('shared with everyone here') : tx('only you') }),
    h('td', { class: 'act' },
      t.mine ? btn(tx('edit'), null, edit(t)) : btn(tx('copy'), tx('a copy of your own, to change'), copy(t)),
      t.mine || S.me.admin ? btn(tx('remove'), null, remove(t), 'danger') : null)));
  return win(tx('look'), [
    cards,
    h('div', { class: 'look-row' }, h('span', { class: 'lbl', text: tx('night / day') }), modes,
      h('span', { class: 'lbl', text: tx('accent') }), accent),
    h('p', { class: 'dim small', text: tx('the look is kept with your account and follows you to every browser; night / day and the accent are this browser\'s, unless "as the device".') }),
    h('div', { class: 'lbl', style: 'margin-top:14px', text: tx('themes') }),
    rows.length ? h('table', { class: 'x11' }, h('tbody', {}, rows))
      : h('p', { class: 'dim', text: tx('none yet. a theme is a style sheet of your own over x11 or modern; share it and everyone here may use it.') }),
    h('div', { class: 'row' }, btn(tx('new theme'), null, () => themeDialog(null, again), 'primary'))]);
}

/* ---- settings: password, storage, phones, API keys ---- */
async function settingsPage() {
  const [mounts, devices, keys, dav, themes] = await Promise.all([api('GET', '/api/mounts'), api('GET', '/api/devices'), api('GET', '/api/keys'),
    api('GET', '/api/account/dav-passwords').catch(() => null), api('GET', '/api/themes').catch(() => ({ mine: [], shared: [] }))]);
  const old = h('input', { type: 'password', autocomplete: 'current-password' });
  const n1 = h('input', { type: 'password', autocomplete: 'new-password' });
  const n2 = h('input', { type: 'password', autocomplete: 'new-password' });
  const change = btn(tx('change password'), null, async () => {
    if (n1.value !== n2.value) { toast(tx('the new passwords differ'), 'err'); return; }
    try {
      await api('POST', '/api/password', { old: old.value, new: n1.value });
      old.value = n1.value = n2.value = '';
      toast(tx('password changed'));
    } catch (e) { fail(e); }
  }, 'primary');
  const again = () => navigate(location.pathname, true);
  const phones = phonesWin(devices, again);
  const rows = mounts.map(m => h('tr', {},
    h('td', {}, h('a', { href: U.files(m.loc, '/'), text: m.name })),
    h('td', { text: m.username + '@' + m.host + (m.port !== 22 ? ':' + m.port : '') }),
    h('td', { class: 'dim', text: m.root || tx('(login folder)') }),
    h('td', { class: 'dim small', text: m.host_key || '' }),
    h('td', { class: 'act' },
      btn(tx('test'), tx('connect now'), () => api('POST', '/api/mounts/' + m.id + '/test').then(r => toast(txn(r.entries, 'ok: {n} entry', 'ok: {n} entries')), fail)),
      btn(tx('edit'), null, () => mountDialog(m).then(v => { if (v) again(); })),
      btn(tx('remove'), tx('only the connection; no files are touched'), async () => {
        if (await confirmBox(tx('remove storage'), tx('remove {name}? files on the server stay; shares and links into it stop working.', { name: m.name }), tx('remove'), true)) api('DELETE', '/api/mounts/' + m.id).then(again, fail);
      }, 'danger'))));
  const el = h('div', { class: 'stack' },
    lookWin(themes, again),
    win(tx('account'), [h('p', {}, tx('logged in as') + ' ', h('b', { text: S.me.username }), S.me.admin ? ' (' + tx('admin') + ')' : ''),
      h('div', { class: 'form3' }, field(tx('current password'), old), field(tx('new password'), n1), field(tx('new password again'), n2)), h('div', { class: 'row' }, change)]),
    win(tx('external storage (sftp)'), [
      rows.length ? h('table', { class: 'x11' }, h('thead', {}, h('tr', {}, ['name', 'login', 'folder', 'host key', ''].map(t => h('th', { text: tx(t) })))), h('tbody', {}, rows))
        : h('p', { class: 'dim', text: tx('none yet. storage shows up under places in the file list, only for you.') }),
      h('div', { class: 'row' }, btn(tx('add sftp storage'), null, () => mountDialog(null).then(v => { if (v) again(); }), 'primary'))]),
    phones.el,
    dav ? davWin(dav, again) : null,
    // Round 28: where documents open, for this browser
    S.me.office || S.me.craft ? win(tx('editing documents'), [
      // Round 62: Word's, Excel's and PowerPoint's own formats
      S.me.craft && craftRuns() ? h('div', {}, h('p', { text: tx('Word, Excel and PowerPoint files (docx, xlsx, pptx):') }),
        ...[['on', tx('in WordCraft, GridCraft and DeckCraft: several people at once, and without a connection too')],
          ...(S.me.office ? [['off', tx('in LibreOffice, as all the other formats')]] : [['off', tx('only looked at, in osada\'s own view')]])].map(([v, label]) => {
          const r = h('input', { type: 'radio', name: 'craft', value: v, checked: (localStorage.getItem('osada.craft') === 'off' ? 'off' : 'on') === v });
          r.addEventListener('change', () => { if (r.checked) { localStorage.setItem('osada.craft', v); toast(tx('set for this browser')); } });
          return h('label', { class: 'chk block' }, r, ' ', label);
        }), S.me.office ? h('p', { text: tx('all other documents:') }) : null) : null,
      ...(S.me.office ? [
      h('div', {}, ...[['office', tx('in the office: LibreOffice in the browser, everything it has, macros too (needs a big screen and 2 GB of memory)')],
        ['quick', tx('in the quick editors: light, for phones and small changes (odt, ods, odp, rtf; other formats become a copy)')]].map(([v, label]) => {
        const r = h('input', { type: 'radio', name: 'editor', value: v, checked: (localStorage.getItem('osada.editor') || 'office') === v });
        r.addEventListener('change', () => { if (r.checked) { localStorage.setItem('osada.editor', v); toast(tx('documents open {where} now', { where: v === 'office' ? tx('in the office') : tx('in the quick editors') })); } });
        return h('label', { class: 'chk block' }, r, ' ', label);
      })),
      h('p', { class: 'dim', text: tx('both save by themselves and take in what others save meanwhile. the file page has the other one too (edit / quick edit).') }),
      // Round 34: LibreOffice behind a document's view, for this browser
      (() => {
        const c = h('input', { type: 'checkbox', checked: localStorage.getItem('osada.behind') !== 'off' });
        c.addEventListener('change', () => localStorage.setItem('osada.behind', c.checked ? 'on' : 'off'));
        // Round 36: a document's or a spreadsheet's page is the office itself (or osada's page of it)
        const f = h('input', { type: 'checkbox', checked: localStorage.getItem('osada.officeFirst') !== 'off' });
        f.addEventListener('change', () => localStorage.setItem('osada.officeFirst', f.checked ? 'on' : 'off'));
        return h('div', {}, h('label', { class: 'chk block' }, c, ' ', tx('open LibreOffice behind a document\'s view, so that edit is at once (about 1 GB of memory while the view is open; computers only)')),
          h('label', { class: 'chk block' }, f, ' ', tx('open documents and spreadsheets in the office at once (else osada\'s page of them first)')));
      })()] : [])]) : null,
    // Round 33: the width a csv's columns open with, for the person in every browser
    win(tx('csv files'), [field(tx('default column width'), colWidthSelect(S.me.prefs ? S.me.prefs.csv_col_width : undefined,
      v => setPref('csv_col_width', v).then(() => toast(tx('csv files open with this column width now'))).catch(fail))),
    h('p', { class: 'dim', text: tx("LibreOffice opens a csv with 2.26 cm columns. the csv editor's toolbar has this too.") })]),
    win(tx('API keys'), [
      keys.length ? h('table', { class: 'x11' }, h('thead', {}, h('tr', {}, ['name', 'folder', 'access', 'expires', 'last used', ''].map(t => h('th', { text: tx(t) })))), h('tbody', {}, keyRows(keys, again, true)))
        : h('p', { class: 'dim', text: tx('none yet. a key lets a program list, download and (if it may edit) upload, move and delete files in one folder.') }),
      h('p', { class: 'dim', text: tx('make one with share on a folder in the file list.') })]),
    win(tx('about'), h('p', { class: 'dim', text: tx('osada {version} on {host}', S.me) + (S.me.remote ? ', ' + tx('reached from outside ({ip})', { ip: S.me.remote }) : '') })));
  return { el, title: tx('settings'), destroy: phones.destroy };
}

return { settingsPage };
});
