/* osada's office (Round 28): the editor for documents, spreadsheets, presentations and drawings,
   LibreOffice in WebAssembly with Basic and VBA, inside osada:
   ?loc=<osada's loc>&path=<the file's path>[&ro=1][&back=<where it was opened from>].
   It saves by itself, as osada's quick editors do (static1/edit.js autosave): a few seconds after
   typing stops (at most 20 s after the first change) what changed goes to the file, with
   If-Match; when someone else saved meanwhile, their file comes in and its changes go into the
   document here in place (office_merge.js), then this one is saved on top. With nothing to save,
   a change made elsewhere comes in by itself. The editing is in osada's files log (open, close,
   the saves counted). LibreOffice's own Save, Save As, Export as PDF, Print and Close come here.
   Derived from zetajs's examples/web-office (MIT, allotropia). */
'use strict';

// all in a block: soffice.js (Emscripten's) has globals of its own (run, ...); only Module is shared
{

const q = new URLSearchParams(location.search);
// the desktop app (desktop/): a file on this computer, read and written through the app (?local=)
const local = q.get('local') && window.osadaDesktop ? window.osadaDesktop : null;
const token = q.get('local') || '';
let loc = q.get('loc') || '';
let readOnly = q.get('ro') === '1';
// Round 31: opened from the file's page, which had no ready-made view of it yet (?via=view); `w`:
// the person may change it (an "edit" button then)
let viaView = q.get('via') === 'view', mayWrite = q.get('w') === '1';
// Round 34: held in a frame of osada's file page (?embed=1): LibreOffice behind the file's view,
// out of sight until "edit", which shows it and turns it into the editor in place. The file page
// and this one speak by messages ({osadaOffice: 1, op}).
const embed = q.get('embed') === '1' && window.parent !== window;
// Round 34: no file of its own: views made for files that have none, one after another, as the
// file page asks (?make=1)
const maker = embed && q.get('make') === '1';
let shownEmbed = false;
const toParent = m => { if (embed) { try { parent.postMessage(Object.assign({ osadaOffice: 1 }, m), location.origin); } catch (e) { /* gone */ } } };
// the file (Round 34: another one may follow in the same LibreOffice, behind osada's file page: setFile)
let pathArg = q.get('path') || '';
let segs = pathArg.split('/').filter(Boolean);
let path = '/' + segs.join('/');
let name = segs[segs.length - 1] || '';
let dir = segs.slice(0, -1);
let ext = (/\.([A-Za-z0-9]{1,8})$/.exec(name) || [, ''])[1].toLowerCase();
let stem = ext ? name.slice(0, -(ext.length + 1)) : name;
const enc = list => list.map(encodeURIComponent).join('/');
const rawOf = list => '/api/raw/' + loc + (list.length ? '/' + enc(list) : '');
const viewOf = list => '/view/' + loc + (list.length ? '/' + enc(list) : '');
const filesOf = list => '/files/' + loc + (list.length ? '/' + enc(list) + '/' : '/');
const lsOf = list => '/api/ls/' + loc + (list.length ? '/' + enc(list) : '');
// the files in LibreOffice's file system: the one open, what is saved, theirs coming in
const DIR = '/tmp/office';
let FILE = DIR + '/file' + (ext ? '.' + ext : '');
let OUT = DIR + '/out' + (ext ? '.' + ext : '');
let THEIRS = DIR + '/theirs' + (ext ? '.' + ext : '');
// the file as it was when this page and osada last agreed (the merge's base), and this page's
// version read back for a merge (Round 29: no model of the document is taken at a save any more)
// each under a name of its own: LibreOffice gives a document it read from a path before for that
// path again, so a base or a read-back under one name was the first one ever
let dotExt = ext ? '.' + ext : '';
let baseN = 0, baseAt = '', mineN = 0;
function keepBase(bytes) {
  const old = baseAt;
  baseAt = DIR + '/base-' + (++baseN) + dotExt;
  FS.writeFile(baseAt, bytes);
  if (old) { try { FS.unlink(old); } catch (e) { /* gone */ } }
  return baseAt;
}
const mineAt = () => DIR + '/mine-' + (++mineN) + dotExt;

const $ = id => document.getElementById(id);
const canvas = $('qtcanvas');
let thrPort = null, etag = null, ready = false;

function say(text, cls) { const m = $('msg'); m.textContent = text || ''; m.className = cls || ''; }
function stopLoading(text, cls) {
  $('loading').classList.remove('asking');
  $('loading').querySelector('.spinner').style.display = 'none';
  $('loading-text').textContent = text;
  $('loading-text').className = cls || '';
}
// as osada's (static1/util.js): a small window, on and then off
let toastT = null;
function toast(text, cls) {
  const t = $('toast');
  const bad = cls === 'bad' || cls === 'err';
  t.querySelector('.titlebar').textContent = bad ? 'error' : cls === 'warn' ? 'note' : 'ok';
  t.querySelector('.titlebar').className = 'titlebar' + (bad ? ' bad' : '');
  t.querySelector('.body').textContent = text;
  t.hidden = false;
  clearTimeout(toastT);
  toastT = setTimeout(() => { t.hidden = true; }, bad ? 6000 : 4000);
}

$('name').textContent = name || 'office';
document.title = name ? `${name} · office` : 'office';
// back where it was opened from (the folder or the file's page), else the folder
const back = q.get('back') || '';
let backTo = back.startsWith('/') && !back.startsWith('//') ? back : loc && segs.length ? filesOf(dir) : '/';
$('close').href = backTo;
// Round 36: osada's own page of the file (a file's page is the office now, ?page=1 the other one)
$('view').href = loc && segs.length ? viewOf(segs) + '?page=1' : '/';
if (local) { $('view').hidden = true; $('saves').title = 'what you change goes to the file a moment after you stop typing; what changes it on disk meanwhile comes in here'; document.querySelector('#topbar .brand').removeAttribute('href'); }

/* ---- the thread: requests with answers ---- */
let reqN = 0;
const waiting = new Map();
// LibreOffice stopped (WebAssembly aborted): nothing more is answered
let dead = '';
function ask(cmd, args) {
  return new Promise(resolve => {
    if (dead) { resolve({ error: 'the office stopped: ' + dead }); return; }
    const id = ++reqN;
    waiting.set(id, { resolve });
    thrPort.postMessage(Object.assign({ id, cmd }, args || {}));
  });
}

// LibreOffice's module: its files next to this page (as full URLs: its threads start from a Blob,
// below, which nothing is relative to)
const here = p => new URL(p, location.href).href;
/* LibreOffice's look as osada's (Round 30): osada's colours (x11.css: night or day, its panels,
   text, borders, the accent) as LibreOffice's theme, dark icons by night. Set where LibreOffice
   reads them as it starts, its user profile: Round 29 set them once it ran, and they did nothing.
   The document itself stays white: a file's own black text would vanish on a dark page. */
function lookXcu() {
  const day = document.documentElement.classList.contains('theme-day');
  const st = getComputedStyle(document.documentElement);
  const D = day ? { bg: 0xccd2da, panel: 0xdbe0e6, 'panel-2': 0xe9edf1, fg: 0x1f262e, 'fg-dim': 0x5a636f, border: 0xa6afbb, accent: 0x3b8a3e }
    : { bg: 0x17110c, panel: 0x201810, 'panel-2': 0x281f16, fg: 0xddd2c4, 'fg-dim': 0x8c7f6d, border: 0x4a3c2d, accent: 0x3b8a3e };
  const c = n => { const m = /^#([0-9a-f]{6})$/i.exec(st.getPropertyValue('--' + n).trim()); return m ? parseInt(m[1], 16) : D[n]; };
  const item = (path, name, value) => `<item oor:path="${path}"><prop oor:name="${name}" oor:op="fuse"><value>${value}</value></prop></item>`;
  const scheme = day ? 'COLOR_SCHEME_LIBREOFFICE_LIGHT' : 'COLOR_SCHEME_LIBREOFFICE_DARK';
  const colours = {
    WindowColor: c('panel'), FaceColor: c('panel'), BaseColor: day ? c('panel-2') : c('bg'), ButtonColor: c('panel-2'),
    MenuBarColor: c('panel'), MenuColor: c('panel'), AppBackground: c('bg'),
    WindowTextColor: c('fg'), ButtonTextColor: c('fg'), MenuTextColor: c('fg'), MenuBarTextColor: c('fg'),
    DisabledColor: c('panel'), DisabledTextColor: c('fg-dim'), InactiveColor: c('panel-2'), InactiveTextColor: c('fg-dim'),
    ShadowColor: c('border'), SeparatorColor: c('border'), MenuBorderColor: c('border'), ActiveBorderColor: c('border'), InactiveBorderColor: c('border'),
    AccentColor: c('accent'), ActiveColor: c('accent'), ActiveTextColor: 0xffffff, MenuHighlightColor: c('accent'), MenuHighlightTextColor: 0xffffff,
    MenuBarHighlightColor: c('accent'), MenuBarHighlightTextColor: 0xffffff,
  };
  return '<?xml version="1.0" encoding="UTF-8"?>\n<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">\n' +
    item('/org.openoffice.Office.Common/Appearance', 'ApplicationAppearance', day ? 1 : 2) +
    item('/org.openoffice.Office.Common/Appearance', 'LibreOfficeTheme', 1) +
    item('/org.openoffice.Office.Common/Misc', 'SymbolStyle', day ? 'colibre' : 'colibre_dark') +
    // Round 37: no rulers in Draw and Impress (osada's look of a page has none)
    item('/org.openoffice.Office.Draw/Layout/Display', 'Ruler', 'false') +
    item('/org.openoffice.Office.Impress/Layout/Display', 'Ruler', 'false') +
    item('/org.openoffice.Office.UI/ColorScheme', 'CurrentColorScheme', scheme) +
    Object.entries(colours).map(([k, v]) => item(`/org.openoffice.Office.UI/ColorScheme/ColorSchemes/org.openoffice.Office.UI:ColorScheme['${scheme}']/${k}`, 'Color', v)).join('') +
    '\n</oor:items>\n';
}
/* Round 40: osada desktop keeps LibreOffice's files on the computer. When its copy is the one this
   site has (SHA256SUMS), they come from there (osada-engine://), not over the network; else from here */
let engineBase = '';
const ENGINE_FILES = /^soffice\.(js|wasm|data|data\.js\.metadata|worker\.js)$/;
function desktopEngine() {
  const d = window.OsadaDesktop;
  if (!d || typeof d.engine !== 'function') return Promise.resolve('');
  return fetch('SHA256SUMS', { credentials: 'same-origin', cache: 'no-cache' }).then(r => (r.ok ? r.text() : ''))
    .then(sums => (sums ? d.engine(here('./'), sums) : '')).then(b => b || '', () => '');
}
var Module = {
  canvas,
  preRun: [() => {
    try { FS.mkdirTree('/instdir/user'); FS.writeFile('/instdir/user/registrymodifications.xcu', lookXcu()); } catch (e) { console.warn('office: its look', e); }
  }],
  uno_scripts: [here('./zeta.js'), here('./office_merge.js'), here('./office_comments.js'), here('./office_thread.js')],
  locateFile: p => (engineBase && ENGINE_FILES.test(p) ? engineBase + p : here(p)),
  // LibreOffice stopped (a crash in WebAssembly): say so, answer what waits, keep the page as it is
  onAbort: what => {
    if (dead) return;
    dead = String(what || 'aborted').slice(0, 200);
    toParent({ op: 'failed', error: dead });
    console.error('office: LibreOffice stopped:', dead);
    // Round 31: its download broke off (the network changed, a blip): once more, by itself
    if (/fetching of the wasm failed|failed to fetch|networkerror/i.test(dead) && !sessionStorage.getItem('office.retried')) {
      sessionStorage.setItem('office.retried', '1');
      say('The download of LibreOffice broke off: trying again…', 'warn');
      setTimeout(() => location.reload(), 1500);
      return;
    }
    for (const [id, w] of waiting) { waiting.delete(id); w.resolve({ id, error: 'the office stopped: ' + dead }); }
    say('The office stopped working (' + dead + '). What was saved is in the file; reload the page to go on.', 'bad');
  },
};

async function call(method, url, body, headers) {
  const r = await fetch(url, { method, credentials: 'same-origin', headers: { 'x-shelf': '1', ...(body ? { 'content-type': 'application/json' } : {}), ...(headers || {}) }, body: body ? JSON.stringify(body) : undefined });
  let data = null;
  try { data = await r.json(); } catch (e) { /* none */ }
  if (!r.ok) { const err = new Error((data && data.error) || `${r.status} ${r.statusText}`); err.status = r.status; throw err; }
  return data;
}

/* ---- the editing in the files log (Round 27): one line when it opens, one when it closes ---- */
const edit = { id: null, stopped: false };
const mine = () => (edit.id ? { 'x-edit-id': edit.id } : {});
// who has it open (Round 29): with someone else, the number of people; their list on hover
const clock = ms => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
// Round 31: each person's tabs too, and where each is (a cell, a page, a slide); your own other tabs
// count, so the list shows when you have it open twice
function present(who) {
  const box = $('present');
  const list = Array.isArray(who) ? who : [];
  if (window.officeTest) window.officeTest.who = list;
  const tabs = list.reduce((n, w) => n + (w.windows || 1), 0);
  if (tabs < 2) { box.hidden = true; return; }
  $('present-n').textContent = list.length > 1 ? String(list.length) : '×' + tabs;
  const where = t => (t.place && t.place.text) || '';
  $('present-list').replaceChildren(...list.map(w => el('div', { class: 'who' },
    el('span', {}, el('b', { text: w.user }), w.me ? el('span', { class: 'dim', text: ' (you)' }) : null),
    el('span', { class: 'dim', text: `${w.view ? 'looking' : 'editing'} since ${clock(w.since)}${w.windows > 1 ? `, ${w.windows} windows` : ''}` }),
    ...(w.tabs || []).filter(t => where(t) || (w.windows > 1)).map(t => el('span', { class: 'tab' + (t.here ? ' here' : '') },
      `${t.here ? 'this tab' : w.me ? 'another tab' : t.view ? 'looking' : 'editing'}${where(t) ? ': ' + where(t) : ''}`)))));
  box.title = list.map(w => w.user + (w.me ? ' (you)' : '') + (w.windows > 1 ? ` ×${w.windows}` : '')).join(', ');
  box.hidden = false;
}
const opened = () => (local ? Promise.resolve() : call('POST', '/api/edit/open', { loc, path, view: readOnly, conn: live.conn }).then(r => { if (!edit.stopped) { edit.id = r.id; present(r.who); if (r.lock) lockedBy(r.lock); } }).catch(() => {}));
function closed() {
  if (!edit.id) return;
  const body = JSON.stringify({ id: edit.id });
  edit.id = null;
  if (navigator.sendBeacon) navigator.sendBeacon('/api/edit/close', new Blob([body], { type: 'text/plain' }));
  fetch('/api/edit/close', { method: 'POST', keepalive: true, credentials: 'same-origin', headers: { 'x-shelf': '1', 'content-type': 'text/plain' }, body }).catch(() => {});
}
// still here, and who else is: every 15 s, or with the live stream (Round 31) every minute, as the
// list comes down the stream when it changes. `more`: the stream, where the person is now
let aliveAt = 0;
const alive = more => {
  if (!edit.id) return;
  aliveAt = Date.now();
  call('POST', '/api/edit/alive', { id: edit.id, ...(more || {}) }).then(r => { if (r && r.known === false && !edit.stopped) { edit.id = null; opened(); } else if (r) present(r.who); }).catch(() => {});
};
setInterval(() => { if (!live.conn || Date.now() - aliveAt > 55000) alive(); }, 15000);
window.addEventListener('pagehide', closed);
window.addEventListener('pageshow', e => { if (e.persisted && !edit.id) opened(); });

/* ---- live (Round 31, /static/live.js): who is in the file and where, and saves made elsewhere, at
   once. One stream per browser, shared by all its tabs; without it the list and the looking go on
   as before (polling) ---- */
const live = { conn: null };
let cameIn = '', placeSent = 'null', placeAt = -1;
// every tab hears every event of the browser's; the events say whose (edit), each keeps its own
function liveOn(m) {
  if (!m) return;
  if (!m.event) {
    if (!('conn' in m)) return;
    const was = live.conn;
    live.conn = m.conn || null;
    if (live.conn && live.conn !== was && edit.id) alive({ conn: live.conn, place: JSON.parse(placeSent) });
    return;
  }
  const d = m.data || {};
  if (!edit.id || d.edit !== edit.id) return;
  if (m.event === 'who') present(d.who);
  else if (m.event === 'saved') { tlog('live saved', d.user, d.etag); if (d.etag && d.etag !== etag) cameIn = d.etag; }
  else if (m.event === 'rendition') { if (d.etag === etag) rendered = etag; }
  // Round 32: a comment made in osada's file page: taken in at the next pause
  else if (m.event === 'comments') { if (!d.applied && !d.back) commentsDue = true; }
  // Round 35: cells someone else changed, at once
  else if (m.event === 'cells') cellsIn(d);
  // Round 40: somebody opened it in a program (WebDAV's lock): read only here until it is closed there
  else if (m.event === 'lock') lockedBy(d.lock);
}
function lockedBy(l) {
  if (l) {
    held = 'ro';
    readOnly = true;
    show();
    say(`${l.mine ? 'you have' : l.user + ' has'} it open in ${l.app}: read only here until it is closed there`, 'bad');
  } else if (held === 'ro') {
    say('closed in the program: open it again here to edit', 'dim');
  }
}
if (!local && window.osadaLive) window.osadaLive.on(liveOn);

async function fetchFile() {
  if (local) { const r = await local.read(token); return { bytes: new Uint8Array(r.bytes), etag: r.etag }; }
  if (!loc || !name) throw new Error('Open a document from osada: its page in files, then "edit".');
  const r = await fetch(rawOf(segs), { credentials: 'same-origin', cache: 'no-store', headers: mine() });
  if (r.status === 401) throw new Error('Sign in to osada first, then open the file again.');
  if (!r.ok) throw new Error(`${name}: ${r.status} ${r.statusText}`);
  if (r.status !== 200) throw new Error(`${name} came back incomplete (${r.status}); open it again`);
  return { bytes: new Uint8Array(await r.arrayBuffer()), etag: r.headers.get('etag') };
}

async function putRaw(list, bytes, how) {
  if (local) {
    // the file itself (If-Match: as it was on disk), else a new one next to it
    const self = list.length === segs.length && list.every((x, i) => x === segs[i]);
    return self ? local.write(token, bytes, how) : local.writeNext(token, list[list.length - 1], bytes, how !== 'new');
  }
  const url = rawOf(list) + (how === 'new' ? '?mode=new' : '');
  const headers = { 'x-shelf': '1', ...mine() };
  // the waiting comments put into the document (Round 32): in the file with this save
  const self = list.length === segs.length && list.every((x, i) => x === segs[i]);
  if (self && commentsIn.length) headers['x-comments'] = commentsIn.join(',');
  if (how && how !== 'new') headers['if-match'] = how;
  const r = await fetch(url, { method: 'PUT', credentials: 'same-origin', headers, body: bytes });
  let data = null;
  try { data = await r.json(); } catch (e) { /* not JSON */ }
  return { status: r.status, ok: r.ok, data, error: (data && data.error) || `${r.status} ${r.statusText}` };
}

/* ---- saving by itself ---- */
// Round 29: saving stops LibreOffice for as long as it takes to make the file (0.3 s for 3000 rows),
// so it waits for a real pause (2.5 s), at most 30 s, and even then for a second without typing
const PAUSE = 2500, LONGEST = 30000, TICK = 1000, LOOK = 5000, GAP = 1000, LOOK_LIVE = 30000;
let modified = false, saving = false, held = '', firstChange = 0, lastInput = 0, lastLook = 0, told = 0, failed = '';
let job = Promise.resolve();
const run = f => (job = job.then(f).then(() => { failed = ''; }, e => { if (e.message !== failed) { say(e.message, 'bad'); } failed = e.message; }));
const note = msg => { if (Date.now() - told > 60000) { told = Date.now(); toast(msg, 'warn'); } };
let toldParent = -1;
function show() {
  const m = $('mark');
  m.textContent = saving ? 'saving…' : held ? 'not saved' : modified ? '* modified' : '';
  m.className = 'mark' + (held ? ' bad' : '');
  // the file page asks before it lets the frame go with something unsaved
  const k = (modified ? 1 : 0) + (saving ? 2 : 0) + (held ? 4 : 0);
  if (embed && k !== toldParent) { toldParent = k; toParent({ op: 'state', modified, saving, held }); }
}

/* their file in, its changes into the document here */
async function incoming(why) {
  const cur = await fetchFile();
  tlog('incoming', why || '', cur.etag, etag);
  if (cur.etag && cur.etag === etag) return;
  FS.writeFile(THEIRS, cur.bytes);
  const mp = mineAt();
  const r = await ask('merge', { path: THEIRS, mine: mp });
  try { FS.unlink(mp); } catch (e) { /* not made */ }
  if (!r.ok) {
    // could not be taken in: with nothing changed here their file is opened instead; else this
    // version is kept next to it as a copy, and theirs opened
    console.warn('office: merge', r.error);
    if (window.officeTest) window.officeTest.merges.push({ error: r.error });
    const st = await ask('state');
    if (st.modified && !readOnly) {
      const copy = `${stem} (mine ${new Date().toISOString().slice(0, 16).replace('T', ' ').replace(':', '.')})${ext ? '.' + ext : ''}`;
      const p = await ask('pack', { to: OUT });
      if (!p.ok) throw new Error(p.error);
      const w = await putRaw([...dir, copy], FS.readFile(OUT), 'new');
      if (!w.ok) throw new Error(`${copy}: ${w.error}`);
      toast(`${name} changed elsewhere in a way that could not be merged here: your version is saved as ${copy}`, 'warn');
    }
    const rl = await ask('reload', { path: THEIRS });
    if (!rl.ok) throw new Error(rl.error);
    await ask('base', { path: keepBase(cur.bytes) });
    etag = cur.etag;
    renderAfter = Date.now() + RENDER_OTHERS;
    modified = false;
    show();
    sideSoon();
    if (!st.modified) note(why || 'changed elsewhere: reloaded');
    return;
  }
  // theirs is what osada has now: the base of the next merge
  await ask('base', { path: keepBase(cur.bytes), keep: true });
  etag = cur.etag;
  renderAfter = Date.now() + RENDER_OTHERS;
  modified = !!r.modified;
  show();
  sideSoon();
  const s = r.stats || {};
  tlog('merged', s);
  if (window.officeTest) window.officeTest.merges.push(JSON.parse(JSON.stringify(s, (k, v) => (typeof v === 'bigint' ? String(v) : v))));
  if (s.clashes) note('changed elsewhere meanwhile, also where you changed it: yours kept there');
  else note(why || 'changed elsewhere: their changes came in');
}

async function save() {
  for (let tries = 0; ; tries++) {
    const st = await ask('state');
    if (!st.modified || held) { modified = !!st.modified; show(); return; }
    const p = await ask('pack', { to: OUT });
    if (!p.ok) throw new Error('not saved: ' + p.error);
    saving = true;
    show();
    let w;
    const sent = commentsIn.slice();
    try {
      w = await putRaw(segs, FS.readFile(OUT), etag || '*');
    } finally {
      saving = false;
    }
    if (w.ok && sent.length) commentsIn = commentsIn.filter(x => !sent.includes(x));
    tlog('put', w.status, etag, w.data && w.data.etag, p.rev);
    if (w.ok) {
      etag = (w.data && w.data.etag) || etag;
      renderAfter = Date.now() + RENDER_PAUSE;
      // what osada has now: the base of the next merge (a copy of the file, no model taken)
      const s = await ask('saved', { rev: p.rev, base: keepBase(FS.readFile(OUT)) });
      modified = !!s.modified;
      firstChange = modified ? Date.now() : 0;
      show();
      say(`saved at ${new Date().toLocaleTimeString()}`, 'dim');
      return;
    }
    show();
    if (w.status === 403) { held = 'ro'; readOnly = true; show(); throw new Error(`${name}: you may not change it in osada`); }
    // Round 40: open in a program meanwhile
    if (w.status === 423) { held = 'ro'; readOnly = true; show(); throw new Error(`${name}: not saved: ${w.error}`); }
    if (w.status !== 412 || tries >= 2) throw new Error(`${name}: not saved: ${w.error}`);
    await incoming('changed elsewhere meanwhile: your edits went on top of that version');
  }
}

async function tick() {
  if (!ready) return;
  // where the person is, asked of LibreOffice only after they did something (Round 31)
  const wantPlace = !!edit.id && lastInput > placeAt;
  if (wantPlace) placeAt = Date.now();
  const st = await ask('state', { place: wantPlace });
  modified = !!st.modified;
  show();
  if (wantPlace && 'place' in st) {
    const p = JSON.stringify(st.place || null);
    if (p !== placeSent) { placeSent = p; alive({ place: st.place || null }); }
  }
  if (st.busy) return;
  const now = Date.now();
  if (modified && !readOnly) {
    if (!firstChange) firstChange = now;
    // a pause in typing first; after the longest wait a short one will do (Round 29: never mid-word)
    if (now - lastInput < PAUSE && (now - firstChange < LONGEST || now - lastInput < GAP)) return;
    return save();
  }
  firstChange = 0;
  // typing goes on here: what came in waits for a pause
  if (now - lastInput < PAUSE * 2) return;
  // a save made elsewhere, heard on the live stream: in at once (Round 31)
  if (cameIn) { cameIn = ''; lastLook = now; return incoming(); }
  // comments made in osada's file page meanwhile (Round 32): into the document, saved with it
  if (!local && !readOnly && edit.id && (commentsDue || now - commentsAt > (live.conn ? 120000 : 30000))) return takeComments();
  if (renderDue(now)) return render();
  // without the stream, looked for every 5 s; with it, every 30 s in case an event was missed
  if (document.hidden || now - lastLook < (live.conn ? LOOK_LIVE : LOOK)) return;
  lastLook = now;
  const l = local ? { file: await local.stat(token) } : await call('GET', lsOf(segs));
  if (l.file && l.file.etag && l.file.etag !== etag) await incoming();
}
/* ---- Round 36: osada's look of the file while LibreOffice opens under it (office_look.js): a
   spreadsheet as Calc's grid (from the file, an ODS, or LibreOffice's ODS of it), a text as
   Writer's pages (its PDF view); the bar as it will be. LibreOffice, ready, is put where the look
   was and shows in its place. "edit" meanwhile: it opens for editing straight away. ---- */
const KIND = x => (/^(ods|ots|fods|xlsx|xlsm|xltx|xls|xlt|csv|numbers|et|dif|slk)$/.test(x) ? 'sheet'
  : /^(odt|ott|fodt|docx|docm|dotx|doc|dot|rtf|wpd|pages|wps|abw|lwp|hwp)$/.test(x) ? 'text'
  : /^(odp|otp|fodp|pptx|pptm|potx|ppt|pps|ppsx|key)$/.test(x) ? 'slides' : /^(odg|otg|fodg|vsd|vsdx)$/.test(x) ? 'draw' : 'other');
let look = null, lookGen = 0, editedAtOpen = false;
// Round 36: LibreOffice has the file read only (whoever may not change it); something changed in it
// while the page only looked
let loReadOnly = true, lookChanged = false;
/* looking at a file LibreOffice has editable: the keys that would change it go nowhere (moving,
   selecting, copying and finding stay) */
const LOOK_KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'Home', 'End', 'Tab', 'Escape', 'Shift', 'Control', 'Alt', 'Meta', 'CapsLock', 'NumLock', 'ScrollLock']);
function lookingOnly(e) {
  if (!readOnly || loReadOnly || !ready) return;
  // only what goes to LibreOffice: osada's own fields (share, save a copy, comments) take keys
  const t = e.target;
  if (t !== canvas && t !== document.body && t !== document.documentElement && t !== document && t !== window) return;
  if (e.type.startsWith('key')) {
    if (LOOK_KEYS.has(e.key)) return;
    if ((e.ctrlKey || e.metaKey) && !e.altKey && /^[acf]$/i.test(e.key)) return;
    if (e.type === 'keydown' && e.key && e.key.length === 1 && !e.ctrlKey && !e.metaKey && mayWrite) say('looking at it: "edit" to change it', 'warn');
  }
  e.stopImmediatePropagation();
  e.preventDefault();
}
for (const t of ['keydown', 'keypress', 'keyup', 'beforeinput', 'input', 'paste', 'cut', 'drop', 'compositionstart', 'compositionupdate', 'compositionend']) window.addEventListener(t, lookingOnly, true);
const stageEl = document.querySelector('.stage');
async function renditionPart(part, at) {
  const meta = await fetch(renditionOf(), { credentials: 'same-origin', cache: 'no-store' }).then(r => (r.ok ? r.json() : null)).catch(() => null);
  if (!meta || !(meta.parts || []).includes(part) || (at && bareTag(meta.etag) !== bareTag(at))) return null;
  const r = await fetch(renditionOf() + '?part=' + part, { credentials: 'same-origin' });
  return r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
}
async function lookUp(file) {
  const gen = ++lookGen;
  const kind = KIND(ext);
  // the bar at once, as it will be
  barMake(kind);
  if (!window.OfficeLook || local || maker || !['sheet', 'text', 'slides', 'draw'].includes(kind)) return;
  const t0 = performance.now();
  try {
    let l = null;
    const f = await file;
    if (gen !== lookGen || ready) return;
    if (kind === 'sheet') {
      const bytes = ext === 'ods' ? f.bytes : await renditionPart('ods', f.etag);
      if (bytes && gen === lookGen && !ready) l = await window.OfficeLook.sheet(stageEl, bytes, { editable: mayWrite });
    } else if (kind === 'text') {
      const pdf = await renditionPart('pdf', f.etag);
      if (pdf && gen === lookGen && !ready) l = await window.OfficeLook.pages(stageEl, pdf, { zoom: await window.OfficeLook.zoomOf(f.bytes, ext) });
    } else {
      // Round 37: a presentation's or a drawing's page from its PDF view
      const pdf = await renditionPart('pdf', f.etag);
      if (pdf && gen === lookGen && !ready) l = await window.OfficeLook.slides(stageEl, pdf, kind, kind === 'draw' ? await window.OfficeLook.marginsOf(f.bytes, ext) : null);
    }
    if (!l) return;
    if (gen !== lookGen || ready || revealed) { l.destroy(); return; }
    look = l;
    $('loading').style.display = 'none';
    tlog('look', kind, Math.round(performance.now() - t0));
    if (window.officeTest) window.officeTest.lookMs = Math.round(performance.now());
    toParent({ op: 'look', loc, path: pathArg });
  } catch (e) { console.warn('office: the look', e); }
}
function lookGone(fade) {
  const l = look;
  look = null;
  lookGen++;
  if (!l) return;
  if (!fade) { l.destroy(); return; }
  l.hide();
  setTimeout(() => l.destroy(), 250);
}
// what LibreOffice shows, kept in sight over it while it opens the file again
function freezeFrame() {
  try {
    if (canvas.style.visibility === 'hidden' || !canvas.width) return null;
    const c = document.createElement('canvas');
    c.className = 'office-look';
    c.width = canvas.width; c.height = canvas.height;
    c.style.width = canvas.clientWidth + 'px'; c.style.height = canvas.clientHeight + 'px';
    c.getContext('2d').drawImage(canvas, 0, 0);
    stageEl.appendChild(c);
    return c;
  } catch (e) { return null; }
}
// opened for editing at once (the person said "edit" before LibreOffice had it)
function editNow() {
  $('edit').hidden = true;
  if (bar) bar.looking(false);
  editedAtOpen = true;
  if (!embed) { const u = new URL(location.href); ['ro', 'via', 'w'].forEach(k => u.searchParams.delete(k)); history.replaceState(history.state, '', u.pathname + u.search + u.hash); }
}

/* ---- the ready-made view (Round 31, renditions.rs): what osada's file page shows at once ----
   Made here after a save, once the person paused a while (making it stands LibreOffice still for a
   moment), and when the file was opened without one. Text, presentations and drawings as a PDF;
   spreadsheets as LibreOffice writes them for the web. Only someone who may change the file
   gives one. */
// the version this page saved: 8 s after a pause; one that came in (a save elsewhere): 30 s, if
// its saver did not make one meanwhile (the desktop app's, an upload's)
const RENDER_PAUSE = 8000, RENDER_OTHERS = 30000;
let rendered = '', renderFailed = '', renderKnown = false, readyAt = 0, renderAfter = Infinity;
const renditionOf = () => '/api/rendition/' + loc + (segs.length ? '/' + enc(segs) : '');
const renderDue = now => !local && renderKnown && (!readOnly || mayWrite) && !lookChanged && !!etag && rendered !== etag && renderFailed !== etag
  && !modified && !saving && now > renderAfter && now - lastInput > RENDER_PAUSE && /^(text|sheet|slides|draw)$/.test(docKind);
async function render() {
  const at = etag, sheet = docKind === 'sheet', part = sheet ? 'html' : 'pdf';
  const t0 = performance.now();
  let bytes;
  // a PDF with its comments as annotations (Round 32: where each is, for the view's margin)
  const notes = sheet ? '' : JSON.stringify({ ExportNotes: { type: 'boolean', value: 'true' } });
  try { bytes = await exportBytes(sheet ? 'HTML (StarCalc)' : pdfFilter(), part, notes); } catch (e) { renderFailed = at; tlog('rendition', 'export', e.message); return; }
  const took = Math.round(performance.now() - t0);
  if (at !== etag) return;
  let st = 0;
  try {
    const r = await fetch(renditionOf() + '?' + new URLSearchParams({ etag: at, part }), { method: 'PUT', credentials: 'same-origin', headers: { 'x-shelf': '1' }, body: bytes });
    st = r.status;
  } catch (e) { /* home away: next time */ }
  tlog('rendition', st, bytes.length, took);
  if (window.officeTest) window.officeTest.renditions.push({ status: st, size: bytes.length, ms: took, part, etag: at });
  // what goes with it: the comments, a sheet's grid (Round 32)
  if (st === 200) {
    const c = await ask('comments');
    if (c.ok && at === etag) {
      try {
        const r = await fetch(renditionOf() + '?' + new URLSearchParams({ etag: at, part: 'json' }), { method: 'PUT', credentials: 'same-origin', headers: { 'x-shelf': '1' }, body: JSON.stringify(c.list) });
        if (window.officeTest) window.officeTest.renditions.push({ status: r.status, part: 'json', etag: at, comments: (c.list.comments || []).length });
      } catch (e) { /* the view without them */ }
    }
  }
  // Round 36: a spreadsheet not in ODS also as LibreOffice's ODS, for the office's look of it
  if (st === 200 && sheet && ext !== 'ods' && at === etag) {
    try {
      const ods = await exportBytes('calc8', 'ods');
      if (at === etag) await fetch(renditionOf() + '?' + new URLSearchParams({ etag: at, part: 'ods' }), { method: 'PUT', credentials: 'same-origin', headers: { 'x-shelf': '1' }, body: ods });
    } catch (e) { tlog('rendition', 'ods', e.message); }
  }
  // made, or not this person's to make (403), or of a version already gone (409: the next one comes)
  if (st === 200 || st === 403 || st === 409) rendered = at; else renderFailed = at;
}
/* ---- comments made in osada's file page (Round 32, comments.rs): this page edits the file, so it
   takes them (for a minute no other editing does), puts them into the document (LibreOffice's
   own comments: Word and Excel see them too) and saves; the save says which (x-comments) ---- */
const commentsOf = () => '/api/comments/' + loc + (segs.length ? '/' + enc(segs) : '');
let commentsDue = true, commentsAt = 0, commentsIn = [];
async function takeComments() {
  commentsDue = false;
  commentsAt = Date.now();
  let r;
  try { r = await call('POST', '/api/comments/claim', { edit: edit.id, loc, path: segs.join('/') }); } catch (e) { tlog('comments', 'claim', e.message); return; }
  const ops = (r && r.ops) || [];
  if (!ops.length) return;
  const a = await ask('applyComments', { ops });
  if (!a.ok) throw new Error('comments: ' + a.error);
  for (const [id, key] of a.done || []) commentsIn.push(key ? `${id}=${key}` : id);
  // what cannot be done any more (its comment gone): done with too
  for (const [id, why] of a.failed || []) { console.warn('office: comment', id, why); commentsIn.push(id); }
  tlog('comments', ops.length, a.done, a.failed);
  if (window.officeTest) window.officeTest.comments.push({ ops: ops.length, done: a.done, failed: a.failed });
  const st = await ask('state');
  if (!st.modified) await ask('modified');
  modified = true;
  show();
}

function renditionKnown() {
  if (local) return;
  fetch(renditionOf(), { credentials: 'same-origin', cache: 'no-store', headers: { 'x-shelf': '1' } })
    // Round 32: a view without its comments' part (made before) is made again
    // Round 36: a spreadsheet not in ODS: and without LibreOffice's ODS of it (the look's), too
    .then(r => (r.ok ? r.json() : null)).then(j => { if (j && j.etag === etag && (j.parts || []).includes('json') && (docKind !== 'sheet' || ext === 'ods' || (j.parts || []).includes('ods'))) rendered = etag; }, () => {})
    .finally(() => { renderKnown = true; });
}

let running = false;
setInterval(() => { if (running || !thrPort || dead) return; running = true; run(tick).then(() => { running = false; }); }, TICK);
const saveNow = () => run(save);
document.addEventListener('visibilitychange', () => { if (document.hidden && modified && !readOnly) saveNow(); });
for (const ev of ['keydown', 'mousedown', 'wheel', 'compositionupdate']) canvas.addEventListener(ev, () => { lastInput = Date.now(); }, { passive: true, capture: true });

/* ---- LibreOffice's own commands that are the page's ---- */
const FORMATS = {
  text: [['odt', 'writer8', 'ODF text'], ['docx', 'MS Word 2007 XML', 'Word'], ['docm', 'MS Word 2007 XML VBA', 'Word with macros'], ['doc', 'MS Word 97', 'Word 97-2003'],
    ['rtf', 'Rich Text Format', 'rich text'], ['txt', 'Text', 'plain text'], ['html', 'HTML (StarWriter)', 'web page'], ['epub', 'EPUB', 'EPUB'], ['pdf', 'writer_pdf_Export', 'PDF']],
  sheet: [['ods', 'calc8', 'ODF spreadsheet'], ['xlsx', 'Calc MS Excel 2007 XML', 'Excel'], ['xlsm', 'Calc MS Excel 2007 VBA XML', 'Excel with macros'], ['xls', 'MS Excel 97', 'Excel 97-2003'],
    ['csv', 'Text - txt - csv (StarCalc)', 'CSV'], ['html', 'HTML (StarCalc)', 'web page'], ['pdf', 'calc_pdf_Export', 'PDF']],
  slides: [['odp', 'impress8', 'ODF presentation'], ['pptx', 'Impress MS PowerPoint 2007 XML', 'PowerPoint'], ['pptm', 'Impress MS PowerPoint 2007 XML VBA', 'PowerPoint with macros'],
    ['ppt', 'MS PowerPoint 97', 'PowerPoint 97-2003'], ['pdf', 'impress_pdf_Export', 'PDF']],
  draw: [['odg', 'draw8', 'ODF drawing'], ['pdf', 'draw_pdf_Export', 'PDF'], ['svg', 'draw_svg_Export', 'SVG'], ['png', 'draw_png_Export', 'PNG']],
};
let docKind = 'other';
const pdfFilter = () => ({ text: 'writer_pdf_Export', sheet: 'calc_pdf_Export', slides: 'impress_pdf_Export', draw: 'draw_pdf_Export' }[docKind] || 'writer_pdf_Export');

async function exportBytes(filter, toExt, options) {
  const to = DIR + '/export.' + toExt;
  const r = await ask('export', { to, filter, options: options !== undefined ? options : toExt === 'csv' ? '44,34,76,1' : '' });
  if (!r.ok) throw new Error(r.error);
  return FS.readFile(to);
}
function download(bytes, fname, type) {
  const href = URL.createObjectURL(new Blob([bytes], { type: type || 'application/octet-stream' }));
  const a = document.createElement('a');
  a.href = href; a.download = fname;
  document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(href), 60000);
}
async function keepNext(fname, bytes) {
  let w = await putRaw([...dir, fname], bytes, 'new');
  if (w.status === 409) {
    if (!confirm(`${fname} is in osada already. Replace it?`)) return false;
    w = await putRaw([...dir, fname], bytes, '*');
  }
  if (!w.ok) throw new Error(`${fname}: ${w.error}`);
  toast(`saved ${fname} next to ${name}`, 'ok');
  return true;
}

function saveAsDialog(only) {
  const list = (FORMATS[docKind] || []).filter(f => !only || f[0] === only);
  if (!list.length) { toast('this one has no other formats here', 'warn'); return; }
  const sel = el('select', {}, list.map(([x, , label]) => el('option', { value: x, text: `${label} (.${x})` })));
  const other = list.find(f => f[0] !== ext);
  sel.value = only || (other ? other[0] : list[0][0]);
  const nameIn = el('input', { type: 'text', value: stem, class: 'wide', spellcheck: 'false' });
  const where = el('select', {}, el('option', { value: 'save', text: 'save it next to ' + name }), el('option', { value: 'dl', text: 'download it' }));
  if (readOnly) where.value = 'dl';
  const go = async () => {
    const f = list.find(x => x[0] === sel.value);
    const fname = (nameIn.value.trim() || stem) + '.' + f[0];
    box.close();
    try {
      say(`making ${fname}…`, 'dim');
      const bytes = await exportBytes(f[1], f[0]);
      if (where.value === 'dl') download(bytes, fname); else await keepNext(fname, bytes);
      say('', 'dim');
    } catch (e) { say(e.message, 'bad'); }
  };
  const box = dialogBox(only === 'pdf' ? 'export as PDF' : 'save a copy as', [
    el('div', { class: 'row' }, el('span', { class: 'lbl-in', text: 'name' }), nameIn),
    el('div', { class: 'row' }, el('span', { class: 'lbl-in', text: 'format' }), sel),
    el('div', { class: 'row' }, el('span', { class: 'lbl-in', text: 'then' }), where),
    el('div', { class: 'dim', text: `${name} itself stays as it is and goes on saving by itself.` }),
  ], [['cancel', null], ['make it', go, 'primary']]);
}

async function printIt() {
  try {
    say('making a PDF to print…', 'dim');
    const bytes = await exportBytes(pdfFilter(), 'pdf');
    const href = URL.createObjectURL(new Blob([bytes], { type: 'application/pdf' }));
    const w = window.open(href, '_blank');
    if (!w) download(bytes, stem + '.pdf', 'application/pdf');
    say('the PDF opened in a tab: print it from there', 'dim');
  } catch (e) { say(e.message, 'bad'); }
}

/* the view of what was saved, when it is not made yet (Round 34): the next one to open the file
   sees it at once; at most `cap` ms */
async function viewNow(cap) {
  if (local || !ready || dead || (readOnly && !mayWrite) || !etag || rendered === etag || renderFailed === etag || modified || saving
    || !/^(text|sheet|slides|draw)$/.test(docKind)) return;
  say('making its view for osada…', 'dim');
  await Promise.race([render().catch(() => {}), new Promise(r => setTimeout(r, cap))]);
}

async function leave(to) {
  try { if (modified && !readOnly) await saveNow(); } catch (e) { /* asked below */ }
  if ((modified || saving) && !readOnly && !confirm('Not saved to osada yet. Leave anyway?')) return;
  await viewNow(4000);
  modified = saving = false;
  edit.stopped = true;
  closed();
  if (local) { window.close(); return; }
  // in osada's file page: it goes there (and lets this frame go)
  if (embed) { toParent({ op: 'leave', to }); return; }
  location.assign(to);
}

function fromLibreOffice(what) {
  switch (what) {
    case 'save': saveNow(); break;
    case 'saveas': saveAsDialog(); break;
    case 'pdf': saveAsDialog('pdf'); break;
    case 'print': printIt(); break;
    case 'close': leave(backTo); break;
    case 'open': leave(filesOf(dir)); break;
    case 'share': if (!$('share').hidden) shareDialog(); else toast('only the owner shares it', 'warn'); break;
    case 'versions': toast('earlier versions: in osada, the file\'s page, versions', 'dim'); break;
    case 'reload': lastLook = 0; run(() => incoming('reloaded')); break;
    default: console.log('office: from LibreOffice', what);
  }
}

/* ---- osada's bars around LibreOffice (Round 33, /static/officebar.js): LibreOffice's own menus,
   toolbars and status bar are hidden (office_thread.js bars); osada's bar sends LibreOffice's
   commands and shows their state as LibreOffice reports it; where the person is, the words or the
   sum, and the zoom are in osada's status bar; LibreOffice's menus come back on asking, for
   everything osada's bar has not ---- */
let bar = null, menus = false, me = null;
const STATUS = ['.uno:StatePageNumber', '.uno:StateWordCount', '.uno:StatusDocPos', '.uno:StateTableCell', '.uno:PageStatus', '.uno:Zoom'];
// Calc's "1:Average: ; 9:Sum: 0": those with a value
const sumOf = v => String(v && typeof v.Value === 'string' ? v.Value : typeof v === 'string' ? v : '')
  .split(';').map(x => x.replace(/^\s*\d+:/, '').trim()).filter(x => /:\s*\S/.test(x)).join('   ');
function statusIn(c, v) {
  if (c === '.uno:StatePageNumber') $('where').textContent = Array.isArray(v) ? String(v[0] || '') : typeof v === 'string' ? v : '';
  else if (c === '.uno:PageStatus' || c === '.uno:StatusDocPos') $('where').textContent = typeof v === 'string' ? v : '';
  else if (c === '.uno:StateWordCount') $('count').textContent = typeof v === 'string' ? v : '';
  else if (c === '.uno:StateTableCell') $('count').textContent = sumOf(v);
  else if (c === '.uno:Zoom') {
    const z = v && typeof v.Value === 'number' ? v.Value : null;
    $('zoom').hidden = z === null;
    if (z !== null) $('zoom-v').textContent = z + '%';
  }
}
function stateIn(d) {
  if (bar) bar.set(d.c, d.on, d.v, d.none);
  if (STATUS.includes(d.c)) statusIn(d.c, d.v);
  if (window.officeTest) window.officeTest.states[d.c] = { on: d.on, v: d.v, none: !!d.none };
}
async function command(c, args) {
  lastInput = Date.now();
  const r = await ask('uno', { command: c, args });
  if (!r.ok) toast(r.error, 'bad');
  return r;
}
/* Round 36: the bar as the editor's for whoever may change the file (looking, its buttons are off as
   LibreOffice says): from the look on, so nothing moves when LibreOffice comes and when it edits */
function barMake(kind) {
  if (bar || !window.OfficeBar || !['text', 'sheet', 'slides', 'draw'].includes(kind)) return;
  bar = new window.OfficeBar($('officebar'), { kind, readOnly: readOnly && !mayWrite, run: command, act, focus: () => canvas.focus() });
  if (readOnly && mayWrite) bar.looking(true);
  $('officebar').hidden = false;
  window.dispatchEvent(new Event('resize'));
}
async function barsUp() {
  if (!window.OfficeBar || !['text', 'sheet', 'slides', 'draw'].includes(docKind)) return;
  if (bar && bar.opts.kind !== docKind) { bar.destroy(); bar = null; }
  barMake(docKind);
  const w = await ask('watch', { cmds: [...bar.commands(), ...STATUS] });
  if (!w.ok) console.warn('office: the states of commands', w.error);
  ask('fonts').then(r => { if (r.ok && r.fonts && r.fonts.length) bar.fonts(r.fonts); });
  if (docKind === 'text') ask('styles').then(r => { if (r.ok && r.styles) bar.styles(r.styles); });
}
function act(name) {
  if (name === 'menus') {
    menus = !menus;
    ask('bars', { menus }).then(() => { bar.press('menus', menus); canvas.focus(); });
  } else if (name === 'find') command('.uno:SearchDialog');
  else if (name === 'comments') sidePanel(!sideOpen);
  else if (name === 'picture') pickPicture();
}
$('zoom-in').onclick = () => { command('.uno:ZoomPlus'); canvas.focus(); };
$('zoom-out').onclick = () => { command('.uno:ZoomMinus'); canvas.focus(); };
$('zoom-v').onclick = () => command('.uno:Zoom');

/* a picture from this device, into the document where the cursor is (LibreOffice's own Insert
   Image would look in its own files, which are not the person's) */
const PICTURE_MAX = 30 * 1024 * 1024;
let picN = 0;
function pickPicture() {
  const i = el('input', { type: 'file', accept: 'image/*' });
  i.onchange = async () => {
    const f = i.files && i.files[0];
    if (!f) return;
    if (f.size > PICTURE_MAX) { toast(`${f.name} is over 30 MB`, 'bad'); return; }
    // a broken picture stops LibreOffice (an abort, seen with a PNG whose checksums were wrong): the
    // browser reads it first (SVG it cannot read so: LibreOffice's)
    if (!/svg/i.test(f.type)) {
      try { const bm = await createImageBitmap(f); bm.close(); } catch (e) { toast(`${f.name}: not a picture this browser can read`, 'bad'); return; }
    }
    const x = (/\.([A-Za-z0-9]{1,5})$/.exec(f.name) || [, 'png'])[1].toLowerCase();
    const p = DIR + '/picture-' + (++picN) + '.' + x;
    FS.writeFile(p, new Uint8Array(await f.arrayBuffer()));
    lastInput = Date.now();
    const r = await ask('picture', { path: p });
    if (!r.ok) toast(`${f.name}: ${r.error}`, 'bad');
    canvas.focus();
  };
  i.click();
}

/* ---- the side panel (Round 33): the document's comments, as osada's file page shows them beside
   its view: each thread, where it is (a click goes there), answer and resolve here; a new one is
   LibreOffice's own (the bar's comment button) ---- */
let sideOpen = false, sideT = 0, sideList = null;
const SIDE_KEY = 'osada.office.side';
function sidePanel(open) {
  sideOpen = !!open;
  $('side').hidden = !sideOpen;
  if (bar) bar.press('comments', sideOpen);
  try { localStorage.setItem(SIDE_KEY, sideOpen ? '1' : '0'); } catch (e) { /* not kept */ }
  window.dispatchEvent(new Event('resize'));
  if (sideOpen) sideRefresh();
  canvas.focus();
}
$('side-close').onclick = () => sidePanel(false);
// the document changed (or someone else's save came in): the panel again, once it is still
function sideSoon() { if (!sideOpen) return; clearTimeout(sideT); sideT = setTimeout(sideRefresh, 1500); }
async function sideRefresh() {
  if (!sideOpen) return;
  const r = await ask('comments');
  if (!r.ok) { $('side-body').replaceChildren(el('p', { class: 'dim', text: r.error })); return; }
  sideList = r.list;
  sideDraw();
}
const whenOf = at => { const t = Date.parse(at || ''); return isNaN(t) ? '' : new Date(t).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' }); };
// the threads: text comments with their answers (parent), notes and slides' comments with theirs in
// their text (replies)
function threadsOf(l) {
  const cs = (l && l.comments) || [];
  if (l && l.kind === 'text') {
    const roots = cs.filter(c => !c.parent || !cs.some(p => p.key === c.parent));
    return roots.map(c => ({ key: c.key, author: c.author, at: c.at, text: c.text, resolved: c.resolved, where: c.quote ? '“' + c.quote.slice(0, 80) + '”' : '',
      replies: cs.filter(x => x.parent === c.key).map(x => ({ author: x.author, at: x.at, text: x.text })) }));
  }
  return cs.map(c => ({ key: c.key, author: c.author, at: c.at, text: c.text, resolved: false, replies: c.replies || [],
    where: c.where ? (c.where.cell ? `${c.where.sheet}!${c.where.cell}` : `${docKind === 'draw' ? 'page' : 'slide'} ${c.where.page}`) : '' }));
}
let sideShowResolved = false;
function sideDraw() {
  const all = threadsOf(sideList);
  const open = all.filter(t => !t.resolved), done = all.length - open.length;
  const shown = sideShowResolved ? all : open;
  $('side-title').textContent = `comments (${open.length})`;
  const body = $('side-body');
  const kids = [];
  if (!all.length) kids.push(el('p', { class: 'dim', text: readOnly ? 'no comments' : 'no comments yet: the bar\'s comment button adds one where the cursor is' }));
  for (const t of shown) kids.push(threadCard(t));
  if (done) kids.push(el('button', { type: 'button', class: 'side-more', text: sideShowResolved ? 'hide resolved' : `resolved (${done})`, onclick: () => { sideShowResolved = !sideShowResolved; sideDraw(); } }));
  // what is being typed into an answer stays
  const typing = body.querySelector('textarea:focus');
  if (typing && typing.value) return;
  body.replaceChildren(...kids);
}
function threadCard(t) {
  const go = () => ask('showComment', { key: t.key }).then(r => { if (r.ok && !r.shown) toast('that comment is not in the document any more', 'warn'); canvas.focus(); });
  const card = el('div', { class: 'side-card' + (t.resolved ? ' resolved' : '') },
    el('div', { class: 'side-head' }, el('b', { text: t.author || '?' }), el('span', { class: 'dim', text: whenOf(t.at) })),
    t.where ? el('div', { class: 'side-where', text: t.where, title: 'go there', onclick: go }) : null,
    el('div', { class: 'side-text', text: t.text, onclick: go }),
    t.replies.map(x => el('div', { class: 'side-reply' }, el('div', { class: 'side-head' }, el('b', { text: x.author || '?' }), el('span', { class: 'dim', text: whenOf(x.at) })), el('div', { class: 'side-text', text: x.text }))));
  if (!readOnly) {
    const answer = el('textarea', { rows: 1, placeholder: 'answer…' });
    const send = el('button', { type: 'button', text: 'answer', onclick: () => { const v = answer.value.trim(); if (v) commentOp({ kind: 'reply', target: t.key, text: v }); } });
    answer.addEventListener('keydown', e => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) send.click(); });
    const res = el('button', { type: 'button', text: t.resolved ? 'reopen' : 'resolve', title: docKind === 'text' ? '' : 'a resolved note or slide comment is taken out of the file', onclick: () => commentOp({ kind: t.resolved ? 'reopen' : 'resolve', target: t.key }) });
    card.append(el('div', { class: 'side-act' }, answer, send, res));
  }
  return card;
}
let opN = 0;
async function commentOp(op) {
  const name = (me && me.username) || '';
  const full = { id: 'side' + Date.now().toString(36) + (++opN), by: name, name, at: new Date().toISOString(), text: '', ...op };
  lastInput = Date.now();
  const r = await ask('applyComments', { ops: [full] });
  if (!r.ok) { toast(r.error, 'bad'); return; }
  for (const [, why] of r.failed || []) toast(why, 'bad');
  await sideRefresh();
}

/* a file LibreOffice wrote on its own (its Export dialog): next to the one opened */
async function stored(url) {
  const p = decodeURIComponent(String(url || '').replace(/^file:\/\//, ''));
  // Round 36: nor the page's own (the base a look became an edit from: LibreOffice names the
  // document by it, and its saves said "stored" there, base-1.ods next to the file)
  if (!p || p === FILE || /^\/tmp\/office\/(out|export|theirs|base-|mine-)/.test(p)) return;
  let bytes;
  try { bytes = FS.readFile(p); } catch (e) { return; }
  const base = p.split('/').pop();
  const fname = base.startsWith('file.') ? stem + base.slice(4) : base;
  try { await keepNext(fname, bytes); } catch (e) { say(e.message, 'bad'); }
}

function onThread(e, file) {
  const d = e.data;
  if (d.id !== undefined && waiting.has(d.id)) {
    const w = waiting.get(d.id);
    waiting.delete(d.id);
    w.resolve(d);
    return;
  }
  switch (d.cmd) {
    case 'thr_running': if (maker) toParent({ op: 'ready', maker: true }); else start(file); break;
    case 'modified':
      // Round 36: looking, LibreOffice editable: a change (a drag, an autofill) is no edit; "edit"
      // opens the file again first
      if (readOnly && !loReadOnly) { if (d.on) lookChanged = true; break; }
      modified = !!d.on;
      if (modified && !firstChange) firstChange = Date.now();
      show();
      sideSoon();
      break;
    case 'stored': stored(d.url); break;
    case 'cells': cellsOut(d); break;
    case 'uno': fromLibreOffice(d.what); break;
    case 'state': stateIn(d); break;
    default: console.log('office: from the thread', d);
  }
}

/* LibreOffice asks before it opens some files (macros: run them?; a password), in its window: that
   is shown at once for a file with macros or encrypted, and for any file that takes long to open */
function find(bytes, pat) {
  const n = bytes.length - pat.length;
  for (let i = bytes.indexOf(pat[0]); i !== -1 && i <= n; i = bytes.indexOf(pat[0], i + 1)) {
    let j = 1;
    while (j < pat.length && bytes[i + j] === pat[j]) j++;
    if (j === pat.length) return true;
  }
  return false;
}
const ascii = t => [...t].map(c => c.charCodeAt(0)), utf16 = t => [...t].flatMap(c => [c.charCodeAt(0), 0]);
const isCfb = bytes => bytes[0] === 0xd0 && bytes[1] === 0xcf && bytes[2] === 0x11 && bytes[3] === 0xe0;
// macros in it: Basic in an ODF file, VBA in Office's (vbaProject.bin; Word's and Excel's OLE files)
function hasMacros(bytes) {
  if (isCfb(bytes)) return find(bytes, utf16('_VBA_PROJECT')) || find(bytes, utf16('Macros'));
  return find(bytes, ascii('Basic/')) || find(bytes, ascii('vbaProject.bin'));
}
// encrypted: an OLE file where a zip was due (Word, Excel, PowerPoint), ODF's whole-package encryption
function mayAsk(bytes, fname) {
  const ext = (fname.split('.').pop() || '').toLowerCase();
  return (isCfb(bytes) && /x$|m$/.test(ext)) || (!isCfb(bytes) && find(bytes, ascii('encrypted-package')));
}
/* a file with macros: osada asks before LibreOffice opens it (LibreOffice's own question cannot be
   answered here); the answer kept for the file when asked to */
const MACROS_KEY = () => 'osada.macros:' + (local ? 'local:' : loc + ':') + (pathArg || name);
function askMacros() {
  try { const k = localStorage.getItem(MACROS_KEY()); if (k === 'run' || k === 'off') return Promise.resolve(k === 'run'); } catch (e) { /* not kept */ }
  return new Promise(resolve => {
    const keep = el('input', { type: 'checkbox', id: 'macros-keep' });
    let done = false;
    const answer = run => {
      if (done) return;
      done = true;
      if (keep.checked) { try { localStorage.setItem(MACROS_KEY(), run ? 'run' : 'off'); } catch (e) { /* not kept */ } }
      box.close();
      resolve(run);
    };
    const box = dialogBox('macros', [
      el('p', { text: `${name} has macros (Basic or VBA). They run in this page's LibreOffice, on this document: buttons, functions in cells, what happens when it opens. Run them only if you trust where it came from.` }),
      el('label', { class: 'chk' }, keep, ' remember this for this file'),
    ], [['run macros', () => answer(true), 'primary'], ['do not run them', () => answer(false)]], () => answer(false));
  });
}
let revealed = false, macrosAsked = '';
function reveal(why) {
  if (revealed || ready) return;
  revealed = true;
  lookGone(false);
  canvas.style.visibility = 'visible';
  window.dispatchEvent(new Event('resize'));
  $('loading').classList.add('asking');
  $('loading-text').textContent = why;
  if (!embed || shownEmbed) canvas.focus();
}

async function start(file) {
  let f;
  try { f = await file; } catch (err) { stopLoading(err.message, 'bad'); return; }
  try { FS.mkdir(DIR); } catch (err) { /* there */ }
  FS.writeFile(FILE, f.bytes);
  const firstBase = keepBase(f.bytes);
  etag = f.etag;
  // behind a view nothing may ask the person anything (its macros, a password): such a file opens
  // in the office's own page
  if (embed && (hasMacros(f.bytes) || mayAsk(f.bytes, name))) { toParent({ op: 'cannot', why: 'asks' }); stopLoading(`${name} opens in the office's own page`, 'dim'); return; }
  $('loading-text').textContent = `opening ${name}…`;
  try { me = local ? await local.user() : await call('GET', '/api/me'); } catch (e) { /* no name then */ }
  let macros;
  if (hasMacros(f.bytes)) {
    $('loading-text').textContent = `${name} has macros: run them?`;
    macros = await askMacros();
    macrosAsked = macros ? 'run' : 'off';
    $('loading-text').textContent = `opening ${name}${macros ? ' with its macros' : ', its macros off'}…`;
  }
  const asks = mayAsk(f.bytes, name);
  const early = setTimeout(() => reveal(asks ? `${name} is encrypted: LibreOffice asks for its password, below` : `opening ${name}… (if LibreOffice asks something, it is below)`), asks ? 0 : 12000);
  const look = { theme: document.documentElement.classList.contains('theme-day') ? 'day' : 'night' };
  // Round 36: "edit" while LibreOffice was still on its way: it opens the file for editing at once
  if (readOnly && editWanted && mayWrite && held !== 'ro') { readOnly = false; editWanted = false; editNow(); }
  // Round 36: whoever may change it has it editable in LibreOffice from the start: this page only
  // looks (keys that change it held back, no saves) until "edit", which is then at once
  loReadOnly = readOnly && !mayWrite;
  lookChanged = false;
  const r = await ask('open', { url: 'file://' + FILE, base: firstBase, look, ro: loReadOnly, macros, test: testing, user: me ? { name: me.username, mail: me.upn || '' } : null });
  clearTimeout(early);
  if (!r.ok) { stopLoading(`LibreOffice cannot open ${name}: ${r.error}`, 'bad'); return; }
  await hasDocument(r);
}

/* LibreOffice has the document: osada's editing of it, its bars, then it shows */
async function hasDocument(r) {
  docKind = r.kind;
  // behind a view, out of sight: the file page's own look is the person's (one tab, not two); the
  // edit opens when they edit
  if (!(embed && readOnly)) opened();
  renditionKnown();
  // osada's bars (Round 33): before LibreOffice's window shows, so it does not jump
  try { await barsUp(); } catch (e) { console.warn('office: bars', e); }
  let side = null;
  try { side = localStorage.getItem(SIDE_KEY); } catch (e) { /* none kept */ }
  if (side === '1') sidePanel(true);
  // share: the owner's (as in osada's file list; a file's own listing does not say whose it is)
  if (!local) call('GET', lsOf(segs.slice(0, -1))).then(l => { if (l && l.owner) $('share').hidden = false; }).catch(() => {});
  // the embedded window takes the canvas's size
  window.dispatchEvent(new Event('resize'));
  // Round 36: where the look is (the sheet, the rows, the cell; how far down the text)
  if (look) { try { const p = await ask('putAt', { state: look.state() }); tlog('putAt', p); } catch (e) { /* as it opened */ } }
  setTimeout(async () => {
    // "edit" came while it opened: the edit, before anything of LibreOffice shows
    let edited = editedAtOpen;
    editedAtOpen = false;
    if (editWanted && readOnly) { ready = true; edited = true; await becomeEditor(); }
    $('loading').style.display = 'none';
    $('loading').classList.remove('asking');
    canvas.style.visibility = 'visible';
    lookGone(true);
    ready = true;
    readyAt = Date.now();
    // behind a file page that has no view yet: one at once, for the page to show (Round 34)
    renderAfter = readyAt + (embed ? 0 : RENDER_PAUSE);
    sessionStorage.removeItem('office.retried');
    say(readOnly && mayWrite ? 'looking at it: "edit" to change it' : readOnly ? 'read only: you may not change it in osada (changes made elsewhere still come in)' : '', readOnly && !mayWrite ? 'warn' : 'dim');
    $('saves').hidden = readOnly;
    if (!embed || shownEmbed) canvas.focus();
    toParent({ op: 'ready', loc, path: pathArg, readOnly, kind: docKind });
    if (edited) toParent({ op: 'editing', ok: !readOnly });
  }, look ? 500 : 1000);
}

/* Round 34: another file in the same LibreOffice (behind osada's file page: one LibreOffice a tab,
   across the files the person goes through). Only from a page that has nothing unsaved; the file
   opens to look at, as a file page's does. */
function setFile(l, p, w, backUrl) {
  lookGone(false);
  loc = l;
  pathArg = p;
  segs = String(p).split('/').filter(Boolean);
  path = '/' + segs.join('/');
  name = segs[segs.length - 1] || '';
  dir = segs.slice(0, -1);
  ext = (/\.([A-Za-z0-9]{1,8})$/.exec(name) || [, ''])[1].toLowerCase();
  stem = ext ? name.slice(0, -(ext.length + 1)) : name;
  dotExt = ext ? '.' + ext : '';
  FILE = DIR + '/file' + dotExt;
  OUT = DIR + '/out' + dotExt;
  THEIRS = DIR + '/theirs' + dotExt;
  readOnly = true;
  viaView = true;
  mayWrite = !!w;
  backTo = typeof backUrl === 'string' && backUrl.startsWith('/') && !backUrl.startsWith('//') ? backUrl : filesOf(dir);
  $('close').href = backTo;
  $('view').href = viewOf(segs) + '?page=1';
  $('name').textContent = name;
  document.title = `${name} · office`;
  // all that was of the file before
  etag = null; ready = false; modified = false; saving = false; held = ''; firstChange = 0; lastInput = 0; lastLook = 0; told = 0; failed = '';
  rendered = ''; renderFailed = ''; renderKnown = false; readyAt = 0; renderAfter = Infinity;
  commentsDue = true; commentsAt = 0; commentsIn = [];
  cameIn = ''; placeSent = 'null'; placeAt = -1; macrosAsked = ''; revealed = false; docKind = 'other';
  toldParent = -1; becoming = null; editWanted = false; edit.stopped = false; menus = false;
  if (bar) { bar.destroy(); bar = null; }
  $('officebar').hidden = true;
  sideOpen = false; sideList = null; $('side').hidden = true;
  $('present').hidden = true; $('share').hidden = true; $('saves').hidden = true;
  $('edit').hidden = !mayWrite;
  $('where').textContent = ''; $('count').textContent = ''; $('zoom').hidden = true;
  $('loading').style.display = ''; $('loading').querySelector('.spinner').style.display = ''; $('loading-text').textContent = `opening ${name}…`;
  canvas.style.visibility = 'hidden';
  say('');
  show();
}
let switching = false;
async function openOther(m) {
  if (modified || saving) { toParent({ op: 'busy', loc: m.loc, path: m.path }); return; }
  switching = true;
  try {
    // the edit there was (saved): it ends
    if (edit.id) { edit.stopped = true; closed(); }
    setFile(m.loc, m.path, m.w, m.back);
    let f;
    const fp = fetchFile();
    fp.catch(() => {});
    lookUp(fp);
    try { f = await fp; } catch (e) { toParent({ op: 'cannot', why: 'file', loc, path: pathArg, error: e.message }); return; }
    try { FS.mkdir(DIR); } catch (err) { /* there */ }
    FS.writeFile(FILE, f.bytes);
    const firstBase = keepBase(f.bytes);
    etag = f.etag;
    // nothing may ask the person anything behind a page (its macros, a password)
    if (hasMacros(f.bytes) || mayAsk(f.bytes, name)) { toParent({ op: 'cannot', why: 'asks', loc, path: pathArg }); return; }
    if (!me && !local) { try { me = await call('GET', '/api/me'); } catch (e) { /* no name then */ } }
    const look = { theme: document.documentElement.classList.contains('theme-day') ? 'day' : 'night' };
    loReadOnly = !mayWrite;
    lookChanged = false;
    const r = await ask('openHere', { url: 'file://' + FILE, base: firstBase, look, ro: loReadOnly, test: testing, user: me ? { name: me.username, mail: me.upn || '' } : null });
    if (!r.ok) { toParent({ op: 'cannot', why: 'open', loc, path: pathArg, error: r.error }); return; }
    await hasDocument(r);
  } finally { switching = false; }
}

// the tests' hook
// the tests' log: what the page did (saves, looks, merges), JSON-safe
const tlog = (...e) => { if (window.officeTest) window.officeTest.log.push(JSON.stringify([Date.now() % 100000, ...e], (k, v) => (typeof v === 'bigint' ? String(v) : v))); };
let testing = location.hash === '#test';
try { if (sessionStorage.getItem('office.test') === '1') testing = true; } catch (e) { /* not a test */ }
if (testing) window.officeTest = { get look() { return look; }, lookGone, cellsOut: [], cellsIn: [], clashes: [], ask, saveNow, present, becomeEditor, get readOnly() { return readOnly; }, get editId() { return edit.id; }, get file() { return pathArg; }, get engine() { return engineBase; }, merges: [], renditions: [], comments: [], log: [], live, takeComments, states: {}, get bar() { return bar; }, sidePanel, sideRefresh, get commentsIn() { return commentsIn.slice(); }, touch: () => { lastInput = Date.now(); }, get state() { return { modified, saving, held, etag, ready, revealed, macros: macrosAsked, kind: docKind }; } };

$('saveas').onclick = () => saveAsDialog();
// the owner's share (lost from the header in Round 28: LibreOffice's own Share still came here)
$('share').onclick = () => shareDialog();
$('pdf').onclick = () => saveAsDialog('pdf');
$('print').onclick = () => printIt();
$('close').onclick = e => { e.preventDefault(); leave(backTo); };
// in osada's file page "view" is that page's, under this frame
$('view').onclick = e => { e.preventDefault(); if (embed) toParent({ op: 'view' }); else leave($('view').href); };
// Round 31: opened as the file's view (it had no ready-made one): "view" would come back here
if (viaView && !embed) $('view').title = 'osada\'s page of it: its view, comments, versions';
if (embed) document.querySelector('#topbar .brand').addEventListener('click', e => { e.preventDefault(); leave(e.currentTarget.getAttribute('href')); });

/* ---- live cells (Round 35): this person's changed cells to the others at once (osada passes them
   on, numbered: edits.rs), theirs into the document as they come. Of two changes of one cell the
   later (osada's number) wins in every office; the other person's was a clash: said, listed, and
   a click goes there. What is not live (formatting, rows moved, a text) comes with the save. ---- */
const cellsWaiting = new Map();   // sheet!cell → the cell, not yet told
const cellsFlying = new Set();    // sheet!cell: being told now (osada's number not back yet)
const cellsSent = new Map();      // sheet!cell → {seq, at, t}: told, with osada's number
const cellsKnown = new Map();     // sheet!cell → the number of the last change of it seen here
let cellsT = 0, cellsBusy = false, cellsLater = [];
const clashes = [];
const keyOf = o => o.s + '!' + o.c;
function cellsOut(d) {
  if (readOnly || !edit.id || local || d.moved || !Array.isArray(d.cells)) return;
  for (const o of d.cells) cellsWaiting.set(keyOf(o), o);
  clearTimeout(cellsT);
  cellsT = setTimeout(cellsFlush, 80);
}
async function cellsFlush() {
  if (cellsBusy || !cellsWaiting.size || !edit.id) return;
  cellsBusy = true;
  // each with the last change of it this office had seen: theirs then knows whether it saw this
  const list = [...cellsWaiting.values()].map(o => Object.assign({}, o, { b: cellsKnown.get(keyOf(o)) || 0 }));
  cellsWaiting.clear();
  for (const o of list) cellsFlying.add(keyOf(o));
  try {
    const r = await call('POST', '/api/edit/cells', { id: edit.id, cells: list });
    const at = Date.now();
    for (const o of list) { cellsSent.set(keyOf(o), { seq: r.seq, at, t: o.t }); cellsKnown.set(keyOf(o), r.seq); }
    tlog('cells out', list.length, r.seq, r.told);
    if (window.officeTest) window.officeTest.cellsOut.push({ seq: r.seq, cells: list.map(keyOf) });
  } catch (e) { tlog('cells out', e.message); } finally {
    for (const o of list) cellsFlying.delete(keyOf(o));
    cellsBusy = false;
    // theirs that came while these were on their way: now that osada's number is known
    const later = cellsLater;
    cellsLater = [];
    for (const d of later) cellsIn(d);
    if (cellsWaiting.size) { clearTimeout(cellsT); cellsT = setTimeout(cellsFlush, 80); }
  }
}
async function cellsIn(d) {
  if (local || docKind !== 'sheet' || !ready || !Array.isArray(d.cells)) return;
  if (!readOnly && d.cells.some(o => cellsFlying.has(keyOf(o)))) { cellsLater.push(d); return; }
  const take = [];
  for (const o of d.cells) {
    const k = keyOf(o), waiting = cellsWaiting.get(k), sent = cellsSent.get(k);
    // mine, about to go or gone after theirs: mine is the later one, everywhere; neither saw the
    // other: a clash
    if (!readOnly && (waiting || (sent && sent.seq > d.seq))) { clash(o, d, 'mine', waiting ? waiting.t : sent.t); continue; }
    take.push(o);
    // theirs after mine, made without seeing mine: a clash (theirs is in it now, everywhere)
    if (!readOnly && sent && sent.seq > (+o.b || 0)) clash(o, d, 'theirs', sent.t);
  }
  if (!take.length) return;
  const r = await ask('applyCells', { cells: take });
  // typed here that very moment: here it stayed (not seen: it goes to the others as made without
  // theirs), and goes to the others after theirs
  const skipped = new Set((r.ok && r.skipped) || []);
  for (const o of take) if (!skipped.has(keyOf(o))) cellsKnown.set(keyOf(o), d.seq);
  for (const k of skipped) { const o = take.find(x => keyOf(x) === k); if (o) clash(o, d, 'mine', (cellsWaiting.get(k) || {}).t || ''); }
  tlog('cells in', d.seq, d.user, take.length, r.ok && r.n);
  if (window.officeTest) window.officeTest.cellsIn.push({ seq: d.seq, user: d.user, cells: take.map(keyOf), n: r.n });
}
// a cell both changed: red in the status bar until looked at (each click goes to one, the latest
// first), the message too; listed for the tests
let clashEl = null, clashSeen = 0;
function clash(o, d, kept, mine) {
  const k = keyOf(o);
  const c = { cell: k, sheet: o.s, addr: o.c, by: d.user, kept, mine: mine || '', theirs: o.t || '', at: Date.now() };
  clashes.push(c);
  if (clashes.length > 50) clashes.shift();
  if (window.officeTest) window.officeTest.clashes.push(c);
  const text = kept === 'theirs' ? `${k}: ${d.user} changed it after you (${c.mine || 'empty'} → ${c.theirs || 'empty'})` : `${k}: you changed it after ${d.user} (theirs was ${c.theirs || 'empty'})`;
  say(text, 'bad');
  if (!clashEl) {
    clashEl = el('span', { class: 'st clash', id: 'clash', title: 'cells two people changed at once: the later change is in each, for everyone; click to go to them' });
    clashEl.addEventListener('click', () => {
      const left = clashes.slice(clashSeen);
      const g = left.length ? left[left.length - 1] : clashes[clashes.length - 1];
      clashSeen = clashes.length;
      showClashes();
      if (g) { say(g.kept === 'theirs' ? `${g.cell}: ${g.by} changed it after you (${g.mine || 'empty'} → ${g.theirs || 'empty'})` : `${g.cell}: you changed it after ${g.by}`, 'bad'); ask('gotoCell', { sheet: g.sheet, cell: g.addr }).then(() => canvas.focus()); }
    });
    $('where').before(clashEl);
  }
  showClashes();
}
function showClashes() {
  const n = clashes.length - clashSeen;
  clashEl.hidden = !clashes.length;
  clashEl.textContent = n > 0 ? `⚠ ${n} ${n === 1 ? 'cell' : 'cells'} changed by two at once` : `⚠ ${clashes.length} earlier`;
  clashEl.className = 'st clash' + (n > 0 ? ' bad' : '');
}

/* Round 34: the maker's work: a file of osada's (loc, path at the etag the file page listed) read,
   its view made in LibreOffice (office_thread.js makeView), given to osada with that etag */
let makeQ = Promise.resolve();
const bareTag = t => String(t || '').replace(/^W\//, '').replace(/"/g, '');
async function makeOne(m) {
  const ss = String(m.path || '').split('/').filter(Boolean), nm = ss[ss.length - 1] || '';
  const x = (/\.([A-Za-z0-9]{1,8})$/.exec(nm) || [, ''])[1].toLowerCase();
  const r = await fetch('/api/raw/' + m.loc + '/' + enc(ss), { credentials: 'same-origin', cache: 'no-store' });
  if (!r.ok) return { status: r.status };
  const tag = r.headers.get('etag');
  if (m.etag && bareTag(tag) !== bareTag(m.etag)) return { status: 'changed' };
  const bytes = new Uint8Array(await r.arrayBuffer());
  // a password to ask for: it waits for someone to open it
  if (mayAsk(bytes, nm)) return { status: 'asks' };
  try { FS.mkdirTree('/tmp/make'); } catch (e) { /* there */ }
  const src = '/tmp/make/in' + (x ? '.' + x : '');
  FS.writeFile(src, bytes);
  const t0 = performance.now();
  const v = await ask('makeView', { path: src, out: '/tmp/make/out' });
  try { FS.unlink(src); } catch (e) { /* gone */ }
  if (!v.ok) return { status: 'failed', error: v.error };
  const out = FS.readFile(v.to);
  try { FS.unlink(v.to); } catch (e) { /* gone */ }
  const put = (part, body) => fetch('/api/rendition/' + m.loc + '/' + enc(ss) + '?' + new URLSearchParams({ etag: bareTag(tag), part }),
    { method: 'PUT', credentials: 'same-origin', headers: { 'x-shelf': '1' }, body });
  const p1 = await put(v.part, out);
  if (p1.status === 200 && v.list) await put('json', JSON.stringify(v.list));
  if (p1.status === 200 && v.ods) {
    try { await put('ods', FS.readFile(v.ods)); } catch (e) { /* the look waits for another time */ }
  }
  if (v.ods) { try { FS.unlink(v.ods); } catch (e) { /* gone */ } }
  return { status: p1.status, part: v.part, size: out.length, ms: Math.round(performance.now() - t0) };
}

/* Round 34: looking → editing in place: the same LibreOffice opens the document again for editing
   (where the person was kept), osada's look at it becomes an edit (the files log, who has it
   open), the bar gets its buttons. No page loaded again, no LibreOffice started again. */
let becoming = null, editWanted = false;
function becomeEditor() {
  if (!readOnly || !mayWrite || held === 'ro') return Promise.resolve(!readOnly);
  // not open yet: as soon as it is
  if (!ready) { editWanted = true; say('it opens for editing as soon as LibreOffice has it', 'dim'); return Promise.resolve(false); }
  if (becoming) return becoming;
  editWanted = false;
  becoming = new Promise(resolve => {
    run(async () => {
      // Round 36: LibreOffice has it editable already (nothing changed while looking): at once
      let still = null;
      if (loReadOnly || lookChanged) {
        say('opening it for editing…', 'dim');
        // what LibreOffice showed stays in sight while it opens the file again
        still = look ? null : freezeFrame();
        const r = await ask('reload', { path: baseAt });
        if (!r.ok) throw new Error('cannot edit it here: ' + r.error);
        loReadOnly = false;
        lookChanged = false;
      }
      readOnly = false;
      if (bar) bar.looking(false);
      if (!embed) { const u = new URL(location.href); ['ro', 'via', 'w'].forEach(k => u.searchParams.delete(k)); history.replaceState(history.state, '', u.pathname + u.search + u.hash); }
      // the look ends, the edit begins
      closed();
      await opened();
      commentsDue = true;
      $('edit').hidden = true;
      $('saves').hidden = false;
      say('editing: it saves by itself', 'dim');
      try { await barsUp(); } catch (e) { console.warn('office: bars', e); }
      if (!$('side').hidden) sideRefresh();
      if (!embed || shownEmbed) canvas.focus();
      if (still) setTimeout(() => { still.classList.add('gone'); setTimeout(() => still.remove(), 200); }, 350);
      tlog('editing');
    }).then(() => { becoming = null; resolve(!readOnly); }, () => { becoming = null; resolve(!readOnly); });
  });
  return becoming;
}
// looking, and allowed to change it: edit here, in place
if (readOnly && mayWrite) {
  $('edit').hidden = false;
  $('edit').onclick = () => { becomeEditor(); };
}
// the file page's word: shown, hidden, edit, save before it goes
if (embed) {
  window.addEventListener('message', e => {
    const m = e.data || {};
    if (e.source !== parent || e.origin !== location.origin || !m.osadaOffice) return;
    if (m.op === 'shown') { shownEmbed = true; window.dispatchEvent(new Event('resize')); if (ready) canvas.focus(); }
    else if (m.op === 'hidden') shownEmbed = false;
    else if (m.op === 'edit') { if (!ready) becomeEditor(); else becomeEditor().then(ok => toParent({ op: 'editing', ok })); }
    else if (m.op === 'save') {
      const done = () => toParent({ op: 'saved', modified, saving, held });
      (modified && !readOnly ? saveNow() : Promise.resolve()).then(done, done);
    }
    // another file in this LibreOffice (Round 34), after what runs now (a save, a look)
    else if (m.op === 'open' && embed && !local) run(() => openOther(m));
    // a view to make (the maker; any page held behind osada's: its LibreOffice is idle meanwhile)
    else if (m.op === 'make') {
      const base = { op: 'made', path: m.path, etag: m.etag };
      makeQ = makeQ.then(() => makeOne(m)).then(r => toParent(Object.assign(base, r)), e => toParent(Object.assign(base, { status: 'failed', error: String((e && e.message) || e) })));
    }
    // the file page went: what is unsaved saved, the view made, the edit closed; then it lets go
    else if (m.op === 'finish') {
      const done = () => { edit.stopped = true; closed(); toParent({ op: 'done' }); };
      (modified && !readOnly ? saveNow() : Promise.resolve()).then(() => viewNow(8000)).then(done, done);
    }
  });
}

/* a small window of osada's look */
function dialogBox(title, body, buttons, onDismiss) {
  const close = () => { backEl.remove(); document.removeEventListener('keydown', esc, true); };
  // closed without a button (x, esc, a click beside it)
  const dismiss = () => { close(); if (onDismiss) onDismiss(); };
  const esc = ev => { if (ev.key === 'Escape') { ev.preventDefault(); dismiss(); } };
  const win = el('div', { class: 'win dlg', role: 'dialog' },
    el('div', { class: 'titlebar' }, el('span', { class: 'grip', text: '::' }), title, el('span', { class: 'spacer' }), el('button', { class: 'dlg-x', text: 'x', title: 'close (esc)', onclick: dismiss })),
    el('div', { class: 'body' }, body),
    el('div', { class: 'dlg-buttons' }, buttons.map(([label, f, cls]) => el('button', { class: cls || '', text: label, onclick: f || dismiss }))));
  const backEl = el('div', { class: 'dlg-back', onclick: ev => { if (ev.target === backEl) dismiss(); } }, win);
  document.body.append(backEl);
  document.addEventListener('keydown', esc, true);
  return { close };
}

/* ---- share (as osada's file list does): users of this server, public links ---- */
function el(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v); else if (k === 'text') e.textContent = v; else e.setAttribute(k, v === true ? '' : v);
  }
  for (const k of kids.flat()) if (k != null && k !== false) e.append(k);
  return e;
}
const day = t => t ? new Date(t * 1000).toLocaleDateString() : '';
function shareDialog() {
  const path = '/' + segs.join('/');
  const qs = '?loc=' + encodeURIComponent(loc) + '&path=' + encodeURIComponent(path);
  const body = el('div', { class: 'body' }, el('div', { class: 'dim', text: 'loading…' }));
  const close = () => { back.remove(); document.removeEventListener('keydown', esc, true); };
  const esc = e => { if (e.key === 'Escape') { e.preventDefault(); close(); } };
  const win = el('div', { class: 'win dlg wide', role: 'dialog' },
    el('div', { class: 'titlebar' }, el('span', { class: 'grip', text: '::' }), `share ${name}`, el('span', { class: 'spacer' }), el('button', { class: 'dlg-x', text: 'x', title: 'close (esc)', onclick: close })),
    body, el('div', { class: 'dlg-buttons' }, el('button', { class: 'primary', text: 'close', onclick: close })));
  const back = el('div', { class: 'dlg-back', onclick: e => { if (e.target === back) close(); } }, win);
  document.body.append(back);
  document.addEventListener('keydown', esc, true);
  const fail = e => say(e.message, 'bad');
  // Round 21, as osada's own share window: the search on top (this server, federated instances,
  // public e-mail: a view-only link mailed from your mailbox), then who has it and the links
  const find = el('input', { type: 'search', class: 'share-find', placeholder: 'a name, or anyone\'s address: user@domain', autocomplete: 'off', spellcheck: 'false' });
  const results = el('div', { class: 'share-results', hidden: true });
  const below = el('div', {}, el('div', { class: 'dim', text: 'loading…' }));
  body.replaceChildren(el('div', { class: 'row' }, find, el('button', { class: 'primary', text: 'search', title: 'this server, then federated instances, then public e-mail', onclick: () => search() })), results, below);
  let item = null, asked = 0, timer = null;
  const lbl = t => el('span', { class: 'lbl', text: t });
  async function search() {
    const text = find.value.trim();
    if (text.length < 2) { results.hidden = true; return; }
    const mine = ++asked;
    let r;
    try { r = await call('GET', '/api/people?q=' + encodeURIComponent(text)); } catch (e) { fail(e); return; }
    if (mine !== asked) return;
    const taken = new Set(((item && item.shares) || []).map(x => x.user));
    const local = r.local.map(p => {
      const w = el('input', { type: 'checkbox', title: 'can change it' });
      return el('tr', { class: 'person' }, el('td', {}, el('b', { text: p.display })), el('td', { class: 'mono', text: p.upn }),
        el('td', {}, p.me || taken.has(p.user) ? null : el('label', {}, w, ' can edit')),
        el('td', { class: 'act' }, p.me ? el('span', { class: 'dim', text: '(you)' }) : taken.has(p.user) ? el('span', { class: 'ok', text: 'shared' })
          : el('button', { class: 'primary', text: 'share', onclick: () => call('POST', '/api/shares', { loc, path, user: p.user, write: w.checked }).then(() => { say(`shared with ${p.upn}`, 'ok'); load().then(search); }, fail) })));
    });
    const parts = [lbl('1. on this server'), local.length ? el('table', { class: 'x11' }, el('tbody', {}, local)) : el('div', { class: 'dim', text: 'nobody here matches' }),
      lbl('2. federated instances'), r.federated.length ? el('table', { class: 'x11' }, el('tbody', {}, r.federated.map(p => el('tr', { class: 'person fed' }, el('td', {}, el('b', { text: p.display || p.upn })), el('td', { class: 'mono', text: p.upn }),
        el('td', { class: 'dim', text: `on ${p.instance}, view only` }),
        el('td', { class: 'act' }, ((item && item.federated) || []).some(f => f.upn === p.upn) ? el('span', { class: 'ok', text: 'shared' })
          : el('button', { class: 'primary', text: 'share', onclick: () => call('POST', '/api/shares', { loc, path, user: p.upn, write: false }).then(() => { say(`shared with ${p.upn}`, 'ok'); load().then(search); }, fail) }))))))
        : el('div', { class: 'dim', text: r.federation === 'none' ? 'none set up' : r.federation === 'unreachable' ? 'their instance does not answer' : 'nobody there matches' })];
    if (r.email) {
      const e = r.email;
      parts.push(lbl('3. public e-mail'));
      if (!e.can_send) parts.push(el('div', { class: 'bad', text: `${e.address}: cannot mail a link to it: ${e.why_not}` }));
      else {
        const days = el('input', { type: 'number', min: 1, max: 3650, placeholder: 'never', class: 'num' });
        parts.push(el('div', { class: 'dim', text: `${e.address} is nobody here: they get a link to open it, view only, mailed from your mailbox.` }),
          el('div', { class: 'row' }, el('span', { class: 'dim', text: 'expires after' }), days, el('span', { class: 'dim', text: 'days' }),
            el('button', { class: 'primary', text: 'send link', onclick: ev => {
              ev.target.disabled = true;
              call('POST', '/api/links', { loc, path, days: days.value ? +days.value : null, send_to: e.address })
                .then(() => { say(`public link sent to ${e.address}`, 'ok'); find.value = ''; results.hidden = true; load(); }, err => { fail(err); ev.target.disabled = false; });
            } })));
      }
    } else if (text.includes('@') && !local.length) parts.push(el('div', { class: 'dim', text: 'not an e-mail address' }));
    results.replaceChildren(...parts);
    results.hidden = false;
  }
  find.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(search, 250); });
  find.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); clearTimeout(timer); search(); } });
  setTimeout(() => find.focus(), 0);
  async function load() {
    const it = item = await call('GET', '/api/shares/item' + qs);
    const users = it.shares.map(x => {
      const w = el('input', { type: 'checkbox', checked: x.write, title: 'can change it' });
      w.addEventListener('change', () => call('POST', '/api/shares', { loc, path, user: x.user, write: w.checked }).then(load, fail));
      return el('tr', {}, el('td', {}, el('b', { text: x.display || x.user })), el('td', { class: 'mono', text: x.upn || x.user }), el('td', {}, el('label', {}, w, ' can edit')), el('td', { class: 'dim', text: day(x.created) }),
        el('td', { class: 'act' }, el('button', { text: 'remove', title: `stop sharing with ${x.upn || x.user}`, onclick: () => call('DELETE', '/api/shares/' + x.id).then(load, fail) })));
    });
    // people of federated instances (Round 22): view only
    users.push(...(it.federated || []).map(f => el('tr', { class: 'fed' }, el('td', {}, el('b', { text: f.upn })), el('td', { class: 'dim', text: `on ${f.instance}` }), el('td', { class: 'dim', text: 'view only' }), el('td', { class: 'dim', text: day(f.created) }),
      el('td', { class: 'act' }, el('button', { text: 'remove', title: `stop sharing with ${f.upn}`, onclick: () => call('DELETE', '/api/fedshares/' + f.id).then(load, fail) })))));
    const linkRow = l => {
      const url = new URL(l.url, location.origin).href;
      const expired = l.expires && l.expires * 1000 < Date.now();
      return el('tr', {}, l.sent_to ? el('td', {}, 'public link sent to ', el('b', { class: 'mono', text: l.sent_to })) : null,
        el('td', { class: 'url' }, el('a', { href: url, target: '_blank', rel: 'noopener', text: url })),
        el('td', { class: expired ? 'bad' : 'dim', text: l.expires ? (expired ? `expired ${day(l.expires)}` : `until ${day(l.expires)}`) : 'no expiry' }),
        el('td', { class: 'dim', text: `opened ${l.hits} time${l.hits === 1 ? '' : 's'}` }),
        el('td', { class: 'act' }, el('button', { text: 'copy', onclick: () => navigator.clipboard.writeText(url).then(() => say('link copied', 'ok'), () => say(url, 'dim')) }),
          ' ', el('button', { class: 'danger', text: 'remove', title: 'the link stops working', onclick: () => call('DELETE', '/api/links/' + l.id).then(load, fail) })));
    };
    const sent = it.links.filter(l => l.sent_to).map(linkRow), links = it.links.filter(l => !l.sent_to).map(linkRow);
    const days = el('input', { type: 'number', min: 1, max: 3650, placeholder: 'never', class: 'num' });
    below.replaceChildren(
      lbl('shared with'),
      users.length || sent.length ? el('table', { class: 'x11' }, el('tbody', {}, users, sent)) : el('div', { class: 'dim', text: 'not shared with anyone' }),
      lbl('links: anyone with the link can open it, no login'),
      links.length ? el('table', { class: 'x11' }, el('tbody', {}, links)) : el('div', { class: 'dim', text: 'no links' }),
      el('div', { class: 'row' }, el('span', { class: 'dim', text: 'expires after' }), days, el('span', { class: 'dim', text: 'days' }),
        el('button', { class: 'primary', text: 'create link', onclick: async () => {
          try {
            const r = await call('POST', '/api/links', { loc, path, days: days.value ? +days.value : null });
            const url = new URL(r.url, location.origin).href;
            await navigator.clipboard.writeText(url).then(() => say('link made and copied', 'ok'), () => say('link made', 'ok'));
            load();
          } catch (e) { fail(e); }
        } })));
  }
  load().catch(e => below.replaceChildren(el('div', { class: 'bad', text: e.message })));
}

window.addEventListener('beforeunload', e => { if ((modified || saving) && !readOnly) { e.preventDefault(); e.returnValue = ''; } });
// the wheel scrolls the document, not the page
canvas.addEventListener('wheel', e => e.preventDefault(), { passive: false });
// Qt learns of a changed zoom from a second resize
let lastRatio = window.devicePixelRatio;
window.addEventListener('resize', () => setTimeout(() => {
  if (lastRatio && lastRatio !== window.devicePixelRatio) { lastRatio = false; window.dispatchEvent(new Event('resize')); }
  else if (!lastRatio) lastRatio = window.devicePixelRatio;
}, 100));

if (!window.crossOriginIsolated) {
  toParent({ op: 'cannot', why: 'isolation' });
  stopLoading('This page needs the headers Cross-Origin-Opener-Policy: same-origin and Cross-Origin-Embedder-Policy: require-corp (admin → web → its site → headers).', 'bad');
} else if (!maker && ((!loc && !local) || !name)) {
  toParent({ op: 'cannot', why: 'no file' });
  stopLoading('Open a document from osada: its page in files, then "edit".', 'warn');
} else {
  const file = maker ? null : fetchFile();
  if (file) { file.catch(() => {}); lookUp(file); }
  // Round 30: each of LibreOffice's threads is a Web Worker started from soffice.js, which osada
  // has the browser ask for again each time (a signed-in site: no-cache); LibreOffice waited for
  // that, a round trip to osada per thread (its first save of a big file starts four: 1 s at
  // 150 ms). So soffice.js is fetched once, and the page and every thread start from that copy (a
  // Blob). (Starting the threads before LibreOffice asks for them broke merges: not done.)
  const begin = src => {
    const s = document.createElement('script');
    s.src = src;
    s.onload = () => Module.uno_main.then(port => { thrPort = port; port.onmessage = e => onThread(e, file); });
    s.onerror = () => stopLoading('LibreOffice\'s files are not on this site (soffice.js)', 'bad');
    document.body.appendChild(s);
  };
  desktopEngine().then(base => {
    engineBase = base;
    if (base) tlog('engine from osada desktop', base);
    return fetch(base ? base + 'soffice.js' : 'soffice.js', { credentials: 'same-origin' });
  }).then(r => (r.ok ? r.blob() : Promise.reject(new Error(r.status)))).then(blob => {
    Module.mainScriptUrlOrBlob = blob;
    begin(URL.createObjectURL(blob));
  }, () => { engineBase = ''; begin('soffice.js'); });
}

}
