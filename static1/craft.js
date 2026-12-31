/* osada's page around a Craft editor (Round 62): /craft/open?loc=&path=[&ro=1][&back=].
   WordCraft, GridCraft or DeckCraft (WebAssembly, from /craft/<PIN>/, src/osada1/craft.rs) run in
   this page's own document. What several people do in a document at once, its saving and what
   happens without a connection is the business of osada's crates inside the editor (office/host,
   office/sync); this page is their way to osada. Messages, each a JSON object with a `t` and, some,
   bytes:
     to the editor (osada_in): start, event, http, online, save
     from it (osada_out): http (a request to make), say (how it stands), keep (what this browser
     keeps for when there is no connection), closed
   Opening is reading (Round 43): with ro=1 the person looks on, "edit" lets them write. */
'use strict';
(() => {
const q = new URLSearchParams(location.search);
const loc = { loc: q.get('loc') || '', path: '/' + splitPath(q.get('path') || '').join('/') };
// (a file that is itself what is shared has the path / there: osada says its name)
let name = baseName(loc.path);
const back = q.get('back') || '';
const backTo = () => (back.startsWith('/') && !back.startsWith('//') ? back : splitPath(loc.path).length ? U.files(loc.loc, parentPath(loc.path)) : '/shared');

let app = null;          // the editor: {ext, dir, version}
let mod = null;          // its module
let begun = false;       // it has the document's start
let said = {};           // how it stands (the last `say`)
let may = false;         // the person may change the file (and is not looking on by osada's word)
const edit = { id: null, view: q.get('ro') === '1' };   // the editing (/api/edit)
let conn = null;         // the live stream this browser has
let leaving = false;

// osada's own bar about home not answering says "read only": here the editor says how it is
OFF.bar = h('div');
OFF.changed = on => { if (!on) go(online); };
window.onUnauthorized = () => {
  if (!begun) { location.replace((document.documentElement.dataset.signin || '/login') + '?next=' + encodeURIComponent(location.pathname + location.search)); return; }
  msg(tx('logged out: log in again in another tab, then save'), 'bad');
};

const msg = (t, cls) => { const m = $('#msg'); m.textContent = t || ''; m.className = cls || 'dim'; };
function opening(text, bad, ...acts) {
  const o = $('#opening');
  o.hidden = !text;
  $('.spinner', o).hidden = !!bad;
  $('#opening-text').textContent = text || '';
  $('#opening-text').className = bad ? 'bad' : '';
  $('#opening-act').replaceChildren(...acts);
}
const pageOf = () => U.view(loc.loc, loc.path) + '?page=1';
const libre = () => S.me && S.me.office && S.me.office + '?' + new URLSearchParams({ loc: loc.loc, path: loc.path, ...(edit.view ? { ro: '1' } : {}), back: backTo() });
const link = (href, text) => h('a', { class: 'btn-link', href, text });

// one after another: what tells osada and the editor who this page is
let job = Promise.resolve();
const go = f => (job = job.then(f).catch(e => { console.warn('craft:', e); }));

/* ---- to and from the editor ---- */
function tell(m, bytes) {
  if (!mod) return;
  mod.osada_in(JSON.stringify(m), bytes || undefined);
  mod.osada_tick();
}
function heardOut(json, bytes) {
  const m = JSON.parse(json);
  // (the editor is not to be called from in here)
  if (m.t === 'http') request(m, bytes);
  else if (m.t === 'say') { said = m; queueMicrotask(paint); }
  else if (m.t === 'keep') keep(m.none ? null : bytes, m.pending);
  else if (m.t === 'commented') { if (commented) commented(m.done); }
  else if (m.t === 'closed') leave(backTo(), true);
}

/* a request of the editor's. Status 0: it got nowhere, or a copy answered instead of osada */
async function request(m, body) {
  let status = 0, etag = null, bytes = null;
  const small = !body || body.length < 60000;
  try {
    const r = await fetch(m.path, {
      method: m.method, credentials: 'same-origin', cache: 'no-store', keepalive: leaving && small,
      headers: { 'x-shelf': '1', ...Object.fromEntries(m.headers || []) }, body: m.method === 'GET' ? undefined : body || new Uint8Array(),
      signal: AbortSignal.timeout(small && !/^\/api\/raw\//.test(m.path) ? 30000 : 300000),
    });
    const gone = r.headers.get('x-shelf-offline') || ((r.status === 502 || r.status === 504) && !/json/.test(r.headers.get('content-type') || ''));
    if (gone) setOffline(true);
    else {
      status = r.status;
      etag = r.headers.get('etag');
      bytes = new Uint8Array(await r.arrayBuffer());
      if (status === 401) window.onUnauthorized();
      else setOffline(false);
    }
  } catch (e) { status = 0; bytes = null; }
  tell({ t: 'http', id: m.id, status, etag }, bytes);
}

/* ---- the editing, and the live stream it is told of things by ---- */
const LIVE_WAIT = 4000;
const streamed = () => new Promise(ok => { const t0 = Date.now(); (function look() { if (conn || Date.now() - t0 > LIVE_WAIT) ok(); else setTimeout(look, 50); })(); });
let here = 0;
async function openEdit(view) {
  const r = await api('POST', '/api/edit/open', { loc: loc.loc, path: loc.path, view, conn });
  here = Date.now();
  present(r.who);
  return r.id;
}
function closeEdit(id) {
  if (!id) return;
  const body = JSON.stringify({ id });
  if (!navigator.sendBeacon || !navigator.sendBeacon('/api/edit/close', new Blob([body], { type: 'text/plain' }))) {
    fetch('/api/edit/close', { method: 'POST', keepalive: true, credentials: 'same-origin', headers: { 'x-shelf': '1', 'content-type': 'text/plain' }, body }).catch(() => {});
  }
}
/* the stream is there (again): the editing goes on with it, or a new one */
async function online() {
  if (!begun || !conn || leaving) return;
  if (edit.id) {
    const r = await api('POST', '/api/edit/alive', { id: edit.id, conn });
    here = Date.now();
    if (r.known === false) edit.id = null; else present(r.who);
  }
  if (!edit.id) {
    try { edit.id = await openEdit(edit.view); } catch (e) {
      // it is not there any more, or not for this person: the room is over
      if ((e.status === 403 || e.status === 404) && !offline()) tell({ t: 'event', e: { kind: 'moved' } });
      throw e;
    }
  }
  tell({ t: 'online', edit: edit.id });
}
window.osadaLive.on(m => {
  if (!m.event) {
    if (!('conn' in m) || m.conn === conn) return;
    conn = m.conn || null;
    if (!conn) { if (begun) tell({ t: 'online', edit: null }); } else go(online);
    return;
  }
  const d = m.data || {};
  if (!edit.id || d.edit !== edit.id) return;
  if (m.event === 'who') present(d.who);
  else if (m.event === 'room') {
    if (d.kind === 'moved' && d.path) moved(d.loc, d.path);
    tell({ t: 'event', e: d });
  } else if (m.event === 'comments') { if (!d.applied && !d.back) commentsDue = 1; }
  // checked out, or opened in a program: osada says what that is for this one when it comes in again
  else if (m.event === 'lock') go(online);
});
setInterval(() => {
  if (edit.id && conn && Date.now() - here > 55000) { here = Date.now(); api('POST', '/api/edit/alive', { id: edit.id }).then(r => { if (r.known === false) go(online); else present(r.who); }, () => {}); }
}, 5000);

/* ---- comments made on osada's page of the file while nobody had it open (comments.rs) ----
   The editor puts them into the document, as theirs who made them; osada hears of it once the file
   has them (whoever of those who have it open saved it) */
let commentsDue = 1, commented = null, taking = false;
async function takeComments() {
  const e = edit.id, at = { edit: e, loc: loc.loc, path: loc.path };
  commentsDue = Date.now() + 120000;
  const { ops } = await api('POST', '/api/comments/claim', at);
  if (!ops.length) return;
  commentsDue = Date.now() + 20000;
  const done = await new Promise(ok => { commented = ok; tell({ t: 'comments', ops }); setTimeout(ok, 5000, null); });
  commented = null;
  if (!done) return;
  await new Promise(ok => setTimeout(ok, 400));
  if (!(await settled(40000)) || edit.id !== e) return;
  await api('POST', '/api/comments/taken', { ...at, done });
  commentsDue = Date.now() + 120000;
}
setInterval(() => {
  if (taking || Date.now() < commentsDue || !edit.id || edit.view || !conn || offline() || said.phase !== 'live' || !said.write) return;
  taking = true;
  takeComments().catch(e => { console.warn('craft: comments:', e); commentsDue = Date.now() + 60000; }).finally(() => { taking = false; });
}, 1000);

function moved(l, p) {
  loc.loc = l; loc.path = '/' + splitPath(p).join('/');
  if (baseName(loc.path)) name = baseName(loc.path);
  else api('GET', U.ls(l, p)).then(r => { if (r.file) { name = r.file.name; title(); tell({ t: 'named', name }); } }).catch(() => {});
  q.set('loc', l); q.set('path', p);
  history.replaceState(null, '', location.pathname + '?' + q);
  title();
  if (baseName(loc.path)) tell({ t: 'named', name });
}

/* ---- what this browser keeps of it, for when there is no connection (IndexedDB) ---- */
let base = null;
const db = () => new Promise((ok, no) => {
  const r = indexedDB.open('osada-craft', 1);
  r.onupgradeneeded = () => r.result.createObjectStore('docs', { keyPath: 'key' });
  r.onsuccess = () => {
    base = r.result;
    // (logging out takes all of it away)
    base.onversionchange = () => { base.close(); base = null; };
    base.onclose = () => { base = null; };
    ok(base);
  };
  r.onerror = () => no(r.error);
});
// at once where it can: a page that goes away has no time to wait for anything
const store = (mode, f) => (base ? doStore(base, mode, f) : db().then(d => doStore(d, mode, f)));
const doStore = (d, mode, f) => new Promise((ok, no) => {
  const t = d.transaction('docs', mode), r = f(t.objectStore('docs'));
  t.oncomplete = () => ok(r && r.result);
  t.onerror = t.onabort = () => no(t.error);
  if (leaving && t.commit) t.commit();
});
const keyOf = () => S.me.id + '\n' + loc.loc + '\n' + loc.path;
let kept = null, keptAt = 0, keeping = null;
function keep(bytes, pending) {
  kept = bytes;
  const rec = bytes && { key: keyOf(), user: S.me.id, loc: loc.loc, path: loc.path, name, at: Date.now(), pending: !!pending, bytes };
  const n = ++keptAt, k = keyOf();
  keeping = store('readwrite', s => (rec ? s.put(rec) : s.delete(k))).catch(e => {
    console.warn('craft: not kept:', e);
    if (n === keptAt) kept = null;
  });
}
// whether it has something osada has not: the file list tells of those
let keptPending = null;
function keptState() {
  const p = !!(said.pending || said.unsaved);
  if (!kept || p === keptPending) return;
  keptPending = p;
  const k = keyOf();
  store('readwrite', s => { const r = s.get(k); r.onsuccess = () => { if (r.result) s.put({ ...r.result, pending: p }); }; return r; }).catch(() => {});
}

/* ---- how it stands ---- */
const COLOURS = ['#1a73e8', '#d93025', '#188038', '#9334e6', '#e37400', '#007b83', '#c2185b', '#5f6368'];
let people = [];
function present(who) {
  if (Array.isArray(who)) people = who;
  const box = $('#present'), others = said.others || [];
  const tabs = people.reduce((n, w) => n + (w.windows || 1), 0);
  box.hidden = tabs < 2;
  if (box.hidden) return;
  $('#present-n').textContent = people.length > 1 ? String(people.length) : '×' + tabs;
  $('#present-t').textContent = tx('open now');
  const clock = ms => new Date(ms).toLocaleTimeString(uiLocale(), { hour: '2-digit', minute: '2-digit' });
  $('#present-list').replaceChildren(...people.map(w => {
    const dots = others.filter(o => o.user === w.user).map(o => h('span', { class: 'dot', style: { background: COLOURS[o.slot % 8] } }));
    return h('div', { class: 'who' }, h('span', {}, dots, h('b', { text: w.user }), w.me ? h('span', { class: 'dim', text: ' ' + tx('(you)') }) : null),
      h('span', { class: 'dim', text: (w.view ? tx('looking since {time}', { time: clock(w.since) }) : tx('editing since {time}', { time: clock(w.since) })) + (w.windows > 1 ? ' ×' + w.windows : '') }));
  }));
}
function paint() {
  const s = said;
  if (!s.phase) return;
  if (s.phase === 'opening') return;
  const gone = s.phase === 'error' && s.error !== 'other', shown = !gone || begunOpen;
  if (!shown) {
    opening(tx('{name} did not open: {error}', { name, error: txErr(s.error || '') }), true, ...[libre() && link(libre(), tx('open in LibreOffice')), link(backTo(), tx('close'))].filter(Boolean));
    return;
  }
  if (!begunOpen) { begunOpen = true; opening(''); const c = $('#stage canvas'); if (c) { c.classList.remove('hid'); c.focus(); } }
  $('#edit').hidden = !(edit.view && may) || !!s.lock;
  const m = $('#mark');
  m.textContent = s.saving ? tx('saving…') : s.unsaved ? tx('* not in the file yet') : '';
  m.className = 'mark';
  const l = s.lock;
  let t = '', c = '';
  if (s.phase === 'error') { t = s.error === 'other' ? tx('open elsewhere in another version of the editors: read only here; load this page again') : txErr(s.error); c = 'bad'; }
  else if (s.phase === 'gone') { t = tx('the file is gone, or you may not open it any more'); c = 'bad'; }
  else if (l && l.checkout) { t = l.mine ? tx('you have it checked out on another device: read only here') : tx('{user} has checked it out until {time}: read only here', { user: l.user, time: fmtDate(l.checkout) }); c = 'warn'; }
  else if (l) { t = tx('{user} has it open in {app}: read only here until it is closed there', { user: l.mine ? tx('you') : l.user, app: l.app }); c = 'warn'; }
  else if (s.phase === 'offline' && edit.view) t = tx('no connection');
  else if (s.phase === 'offline' && s.write && (!s.shared || s.checkout)) { t = tx('no connection: it is kept on this device, and goes to osada when there is one'); c = 'warn'; }
  else if (s.phase === 'offline' && s.write) t = tx('no connection…');
  else if (s.phase === 'offline') { t = tx('no connection: read only until there is one, as others have this file too'); c = 'bad'; }
  else if (s.checkout) t = tx('checked out by you: the others read it only');
  else if (edit.view || !s.write) t = may ? tx('looking at it: "edit" to change it') : tx('read only');
  msg(t, c);
  $('#saves').textContent = s.write && s.phase === 'live' && !s.unsaved ? tx('saved') : '';
  if (s.phase === 'gone' || gone) may = false;
  document.title = (s.unsaved ? '* ' : '') + name;
  keptState();
  present();
}
let begunOpen = false;
function title() {
  $('#name').textContent = name;
  $('#name').title = loc.path;
  document.title = name;
  $('#close').href = backTo();
}

/* ---- osada's buttons ---- */
async function editNow() {
  $('#edit').hidden = true;
  const old = edit.id;
  try { edit.id = await openEdit(false); } catch (e) { fail(e); paint(); return; }
  edit.view = false;
  q.delete('ro');
  history.replaceState(null, '', location.pathname + '?' + q);
  tell({ t: 'online', edit: edit.id });
  closeEdit(old);
  const c = $('#stage canvas');
  if (c) c.focus();
}
const cmd = (id, p) => window[app.dir].execute(id, p || {}).then(r => { if (r && r.ok === false) throw new Error(r.error); return r; });
function menu(e) {
  const mine = said.checkout, w = may && !offline();
  let close = null;
  const it = (text, f, title, off) => h('button', { type: 'button', text, title: title || null, disabled: !!off, onclick: () => { close(); Promise.resolve().then(f).catch(fail); } });
  const list = [
    mine ? it(tx('check in'), checkIn, tx('the others can write it again'))
      : it(tx('check out…'), checkOut, tx('only you write it for some days, without a connection too; the others read it'), !w),
    S.me.versions && loc.loc === 'home' ? it(tx('versions'), () => withPart('versions', x => x.versionsDialog(loc.loc, loc.path)), tx('earlier versions of {name}, from the backups', { name }), offline()) : null,
    h('hr'),
    it(tx('download'), () => { h('a', { href: U.raw(loc.loc, loc.path) + '?dl=1', download: '' }).click(); }),
    it(tx('its page in osada'), () => leave(pageOf())),
    libre() ? it(tx('open in LibreOffice'), () => leave(libre()), tx('for what {app} does not have; saving there writes the same file', { app: appName() }), offline()) : null,
    h('hr'),
    h('div', { class: 'dim', style: { padding: '3px 12px' }, text: appName() + ' ' + app.version.replace(/^v/, '') }),
  ];
  const r = e.currentTarget.getBoundingClientRect();
  close = popup(r.right - 230, r.bottom + 2, h('div', { class: 'win craft-menu' }, list));
}
const appName = () => ({ wordcraft: 'WordCraft', gridcraft: 'GridCraft', deckcraft: 'DeckCraft' }[app.dir]);
async function checkOut() {
  if (!(await checkOutDialog({ loc: loc.loc, path: loc.path }, name))) return;
  if (edit.view) await editNow(); else await go(online);
}
async function checkIn() {
  if (offline()) throw new Error(tx('no connection'));
  await settled(8000);
  await api('POST', '/api/checkout/end', { loc: loc.loc, path: loc.path });
  await go(online);
  toast(tx('checked in: the others can write it again'));
}

/* what the editor hands over to store: the document itself (then osada writes it now), a copy, an
   export */
const names = new Set();
function save(e) {
  const d = e.detail || {}, n = baseName(String(d.name || name));
  // (GridCraft hands over a workbook only for its "save as", under the name it has)
  if (!d.saveAs && d.export !== false && (n === name || names.has(n))) { tell({ t: 'save' }); return; }
  if (d.saveAs) names.add(n);
  if (d.bytes) keepAs(n, d.bytes).catch(fail);
}
async function keepAs(n, bytes) {
  const inp = h('input', { type: 'text', value: n === name ? stem(n) + ' (' + tx('copy') + ').' + extOf(n) : n, spellcheck: false, class: 'wide' });
  const dir = parentPath(loc.path), can = !offline() && may && splitPath(loc.path).length > 0;
  const how = await dialog({
    title: tx('save a copy'), body: [field(tx('name'), inp)],
    buttons: [{ label: tx('cancel'), value: null }, { label: tx('download'), value: 'down', primary: !can }, ...(can ? [{ label: tx('next to it'), value: 'next', primary: true }] : [])],
    check: v => (v === 'next' ? checkName(inp.value) : null),
  });
  if (!how) return;
  const to = inp.value.trim() || n;
  if (how === 'down') {
    const a = h('a', { href: URL.createObjectURL(new Blob([bytes])), download: to });
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 60000);
    return;
  }
  const url = U.raw(loc.loc, joinPath(dir, to));
  try { await putRaw(url + '?mode=new', bytes); } catch (x) {
    if (x.status !== 409) throw x;
    if (!(await confirmBox(tx('already there'), tx('{name} exists. replace it?', { name: to }), tx('replace'), true))) return;
    await putRaw(url, bytes);
  }
  toast(tx('{name} is saved next to it', { name: to }));
}

/* until everything is in the file, at most `ms` */
async function settled(ms) {
  if (!said.unsaved) return true;
  tell({ t: 'save' });
  const end = Date.now() + ms;
  while (said.unsaved && Date.now() < end && !offline()) await new Promise(ok => setTimeout(ok, 60));
  return !said.unsaved;
}
async function leave(to, at) {
  if (!at) await settled(6000);
  await keeping;
  if (lost() && !(await confirmBox(tx('not saved'), tx('osada does not have your last changes yet. leave anyway?'), tx('leave'), true))) return;
  leaving = true;
  closeEdit(edit.id);
  edit.id = null;
  location.assign(to);
}
/* something would be gone with this page: osada does not have it, and this browser did not keep it */
const lost = () => !leaving && !!said.pending && !(kept && said.kept);
window.addEventListener('beforeunload', e => { if (begun && said.unsaved) tell({ t: 'save' }); if (lost()) { e.preventDefault(); e.returnValue = 'unsaved'; } });
window.addEventListener('pagehide', () => { leaving = true; if (mod && begun) tell({ t: 'save' }); closeEdit(edit.id); edit.id = null; });
window.addEventListener('pageshow', e => { if (e.persisted) location.reload(); });
document.addEventListener('visibilitychange', () => { if (document.hidden && begun && said.unsaved) tell({ t: 'save' }); });

/* ---- the look: osada's night and day, osada's language ---- */
function look() {
  const day = document.documentElement.classList.contains('theme-day');
  cmd('ui.theme', { value: day ? 'light' : 'dark' }).catch(() => {});
}

/* ---- opening ---- */
function ready() {
  return new Promise((ok, no) => {
    const c = h('canvas', { id: app.dir + '_canvas', class: 'hid', tabindex: '0', 'data-host': 'page' });
    c.addEventListener(app.dir + ':ready', () => ok(), { once: true });
    c.addEventListener(app.dir + ':failed', e => no(new Error((e.detail && e.detail.error) || 'it did not start')), { once: true });
    c.addEventListener(app.dir + ':save', save);
    $('#stage').prepend(c);
    // the editor signs comments and tracked changes with it
    const url = new URL(location.href);
    if (url.searchParams.get('author') !== S.me.username) { url.searchParams.set('author', S.me.username); q.set('author', S.me.username); history.replaceState(null, '', url); }
    const at = '/craft/' + S.me.craft.pin + '/' + app.dir + '/' + app.dir;
    import(at + '.js').then(async m => { await m.default({ module_or_path: at + '_bg.wasm' }); mod = m; }).catch(no);
  });
}
/* the file as this browser has it from before, and whether others get at it, when osada is away */
async function copyOf() {
  const r = await fetch(U.raw(loc.loc, loc.path), { credentials: 'same-origin' }).catch(() => null);
  if (!r || !r.ok) return null;
  let shared = loc.loc !== 'home';
  const up = await api('GET', U.ls(loc.loc, parentPath(loc.path))).catch(() => null);
  const e = up && (up.entries || []).find(x => x.name === name);
  if (e && (e.shared || e.linked)) shared = true;
  return { bytes: new Uint8Array(await r.arrayBuffer()), etag: r.headers.get('etag') || '', shared };
}
async function main() {
  await LANG_READY;
  $('#edit').textContent = tx('edit'); $('#edit').title = tx('change it: everyone who has it open sees it at once; saves by itself');
  $('#share').textContent = tx('share'); $('#more').textContent = '…'; $('#more').title = tx('more');
  $('#close').textContent = tx('close'); $('#close').title = tx('back to osada');
  opening(tx('opening…'));
  S.me = await api('GET', '/api/me');
  if (!loc.loc) throw new Error(tx('nothing to open'));
  const ls = api('GET', U.ls(loc.loc, loc.path)).catch(e => { if (e.status && !offline()) throw e; return null; });
  const had = store('readonly', s => s.get(keyOf())).catch(() => null);
  if (!name) {
    const l = await ls, r = await had;
    name = (l && l.file && l.file.name) || (r && r.name) || '';
    if (!name && offline()) { opening(tx('there is no connection, and this file was not opened on this device before'), true, link(backTo(), tx('close'))); return; }
  }
  if (!name) throw new Error(tx('nothing to open'));
  title();
  app = craftFor(name);
  if (!app) { location.replace(libre() || pageOf()); return; }
  $('#home').append(' ', h('small', { text: '// ' + { docx: tx('documents'), xlsx: tx('spreadsheets'), pptx: tx('presentations') }[app.ext] }));
  opening(tx('opening {name}… the first time the editor comes too (about {mb} MB, then this browser keeps it)', { name, mb: { docx: 21, xlsx: 8, pptx: 9 }[app.ext] }));

  const first = ls.then(async l => {
    may = l ? !!l.write || !!(l.file && l.file.lock) : loc.loc === 'home';
    if (l && !l.write && !(l.file && l.file.lock)) edit.view = true;
    if (offline()) return;
    await streamed();
    if (conn) edit.id = await openEdit(edit.view).catch(e => { if (e.status && !offline()) throw e; return null; });
  });
  const up = ready();
  up.catch(() => {});
  await first;
  const [rec, copy] = [await had, edit.id ? null : await copyOf()];
  try { await up; } catch (e) {
    // no editor here (no WebGL, or it was never here and there is no connection): what there is instead
    console.warn('craft:', e);
    const l = !offline() && libre();
    opening(tx('{app} did not start: {error}', { app: appName(), error: e.message || String(e) }), true, ...[l && link(l, tx('open in LibreOffice')), link(pageOf(), tx('look at it')), link(backTo(), tx('close'))].filter(Boolean));
    return;
  }
  kept = (rec && rec.bytes) || null;
  if (!edit.id && !kept && !copy) { opening(tx('there is no connection, and this file was not opened on this device before'), true, link(backTo(), tx('close'))); return; }
  const k = kept || new Uint8Array(), f = (copy && copy.bytes) || new Uint8Array();
  const both = new Uint8Array(k.length + f.length);
  both.set(k); both.set(f, k.length);
  mod.osada_out(heardOut);
  begun = true;
  const seed = crypto.getRandomValues(new BigUint64Array(1))[0] >> 1n;
  tell({ t: 'start', loc: loc.loc, path: loc.path, name, edit: edit.id, shared: !!(copy && copy.shared), seed: String(seed), kept: k.length, file: f.length, etag: copy ? copy.etag : null, bar: false, texts: {} }, both);
  setInterval(() => mod.osada_tick(), 150);
  look();
  new MutationObserver(look).observe(document.documentElement, { attributes: true, attributeFilter: ['class'] });
  cmd('ui.language', { value: LANG }).catch(() => cmd('ui.language', { value: 'en' }).catch(() => {}));
  $('#share').hidden = !/^(home|g)/.test(loc.loc) || offline();
}
$('#edit').addEventListener('click', editNow);
$('#more').addEventListener('click', menu);
$('#share').addEventListener('click', () => withPart('share', x => x.shareDialog(loc.loc, loc.path, name)).catch(fail));
for (const a of ['#close', '#home']) $(a).addEventListener('click', e => { if (e.button || e.ctrlKey || e.metaKey || e.shiftKey) return; e.preventDefault(); leave(e.currentTarget.href); });
// (for the tests)
window.osadaCraft = { get said() { return said; }, get edit() { return edit; }, get app() { return app; }, get may() { return may; }, get kept() { return kept; }, cmd };
main().catch(e => { opening(txErr(e.message || String(e)), true, link(backTo(), tx('close'))); });
})();
