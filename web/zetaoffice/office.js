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
const loc = q.get('loc') || '';
let readOnly = q.get('ro') === '1';
const segs = (q.get('path') || '').split('/').filter(Boolean);
const path = '/' + segs.join('/');
const name = segs[segs.length - 1] || '';
const dir = segs.slice(0, -1);
const ext = (/\.([A-Za-z0-9]{1,8})$/.exec(name) || [, ''])[1].toLowerCase();
const stem = ext ? name.slice(0, -(ext.length + 1)) : name;
const enc = list => list.map(encodeURIComponent).join('/');
const rawOf = list => '/api/raw/' + loc + (list.length ? '/' + enc(list) : '');
const viewOf = list => '/view/' + loc + (list.length ? '/' + enc(list) : '');
const filesOf = list => '/files/' + loc + (list.length ? '/' + enc(list) + '/' : '/');
const lsOf = list => '/api/ls/' + loc + (list.length ? '/' + enc(list) : '');
// the files in LibreOffice's file system: the one open, what is saved, theirs coming in
const DIR = '/tmp/office';
const FILE = DIR + '/file' + (ext ? '.' + ext : '');
const OUT = DIR + '/out' + (ext ? '.' + ext : '');
const THEIRS = DIR + '/theirs' + (ext ? '.' + ext : '');
// the file as it was when this page and osada last agreed (the merge's base), and this page's
// version read back for a merge (Round 29: no model of the document is taken at a save any more)
// each under a name of its own: LibreOffice gives a document it read from a path before for that
// path again, so a base or a read-back under one name was the first one ever
const dotExt = ext ? '.' + ext : '';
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
const backTo = back.startsWith('/') && !back.startsWith('//') ? back : loc && segs.length ? filesOf(dir) : '/';
$('close').href = backTo;
$('view').href = loc && segs.length ? viewOf(segs) : '/';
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
    item('/org.openoffice.Office.UI/ColorScheme', 'CurrentColorScheme', scheme) +
    Object.entries(colours).map(([k, v]) => item(`/org.openoffice.Office.UI/ColorScheme/ColorSchemes/org.openoffice.Office.UI:ColorScheme['${scheme}']/${k}`, 'Color', v)).join('') +
    '\n</oor:items>\n';
}
var Module = {
  canvas,
  preRun: [() => {
    try { FS.mkdirTree('/instdir/user'); FS.writeFile('/instdir/user/registrymodifications.xcu', lookXcu()); } catch (e) { console.warn('office: its look', e); }
  }],
  uno_scripts: [here('./zeta.js'), here('./office_merge.js'), here('./office_thread.js')],
  locateFile: p => here(p),
  // LibreOffice stopped (a crash in WebAssembly): say so, answer what waits, keep the page as it is
  onAbort: what => {
    if (dead) return;
    dead = String(what || 'aborted').slice(0, 200);
    console.error('office: LibreOffice stopped:', dead);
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
function present(who) {
  const box = $('present');
  const list = Array.isArray(who) ? who : [];
  if (list.length < 2) { box.hidden = true; return; }
  $('present-n').textContent = String(list.length);
  $('present-list').replaceChildren(...list.map(w => el('div', { class: 'who' },
    el('span', {}, el('b', { text: w.user }), w.me ? el('span', { class: 'dim', text: ' (you)' }) : null),
    el('span', { class: 'dim', text: `${w.view ? 'looking' : 'editing'} since ${clock(w.since)}${w.windows > 1 ? `, ${w.windows} windows` : ''}` }))));
  box.title = list.map(w => w.user + (w.me ? ' (you)' : '')).join(', ');
  box.hidden = false;
  if (window.officeTest) window.officeTest.who = list;
}
const opened = () => (local ? Promise.resolve() : call('POST', '/api/edit/open', { loc, path, view: readOnly }).then(r => { if (!edit.stopped) { edit.id = r.id; present(r.who); } }).catch(() => {}));
function closed() {
  if (!edit.id) return;
  const body = JSON.stringify({ id: edit.id });
  edit.id = null;
  if (navigator.sendBeacon) navigator.sendBeacon('/api/edit/close', new Blob([body], { type: 'text/plain' }));
  fetch('/api/edit/close', { method: 'POST', keepalive: true, credentials: 'same-origin', headers: { 'x-shelf': '1', 'content-type': 'text/plain' }, body }).catch(() => {});
}
// still here, and who else is (every 15 s: the list stays fresh)
const alive = () => { if (edit.id) call('POST', '/api/edit/alive', { id: edit.id }).then(r => { if (r && r.known === false && !edit.stopped) { edit.id = null; opened(); } else if (r) present(r.who); }).catch(() => {}); };
setInterval(alive, 15000);
window.addEventListener('pagehide', closed);
window.addEventListener('pageshow', e => { if (e.persisted && !edit.id) opened(); });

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
  if (how && how !== 'new') headers['if-match'] = how;
  const r = await fetch(url, { method: 'PUT', credentials: 'same-origin', headers, body: bytes });
  let data = null;
  try { data = await r.json(); } catch (e) { /* not JSON */ }
  return { status: r.status, ok: r.ok, data, error: (data && data.error) || `${r.status} ${r.statusText}` };
}

/* ---- saving by itself ---- */
// Round 29: saving stops LibreOffice for as long as it takes to make the file (0.3 s for 3000 rows),
// so it waits for a real pause (2.5 s), at most 30 s, and even then for a second without typing
const PAUSE = 2500, LONGEST = 30000, TICK = 1000, LOOK = 5000, GAP = 1000;
let modified = false, saving = false, held = '', firstChange = 0, lastInput = 0, lastLook = 0, told = 0, failed = '';
let job = Promise.resolve();
const run = f => (job = job.then(f).then(() => { failed = ''; }, e => { if (e.message !== failed) { say(e.message, 'bad'); } failed = e.message; }));
const note = msg => { if (Date.now() - told > 60000) { told = Date.now(); toast(msg, 'warn'); } };
function show() {
  const m = $('mark');
  m.textContent = saving ? 'saving…' : held ? 'not saved' : modified ? '* modified' : '';
  m.className = 'mark' + (held ? ' bad' : '');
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
    modified = false;
    show();
    if (!st.modified) note(why || 'changed elsewhere: reloaded');
    return;
  }
  // theirs is what osada has now: the base of the next merge
  await ask('base', { path: keepBase(cur.bytes), keep: true });
  etag = cur.etag;
  modified = !!r.modified;
  show();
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
    try {
      w = await putRaw(segs, FS.readFile(OUT), etag || '*');
    } finally {
      saving = false;
    }
    tlog('put', w.status, etag, w.data && w.data.etag, p.rev);
    if (w.ok) {
      etag = (w.data && w.data.etag) || etag;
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
    if (w.status !== 412 || tries >= 2) throw new Error(`${name}: not saved: ${w.error}`);
    await incoming('changed elsewhere meanwhile: your edits went on top of that version');
  }
}

async function tick() {
  if (!ready) return;
  const st = await ask('state');
  modified = !!st.modified;
  show();
  if (st.busy) return;
  const now = Date.now();
  if (modified && !readOnly) {
    if (!firstChange) firstChange = now;
    // a pause in typing first; after the longest wait a short one will do (Round 29: never mid-word)
    if (now - lastInput < PAUSE && (now - firstChange < LONGEST || now - lastInput < GAP)) return;
    return save();
  }
  firstChange = 0;
  if (document.hidden || now - lastLook < LOOK) return;
  // typing goes on here: what came in waits for a pause
  if (now - lastInput < PAUSE * 2) return;
  lastLook = now;
  const l = local ? { file: await local.stat(token) } : await call('GET', lsOf(segs));
  if (l.file && l.file.etag && l.file.etag !== etag) await incoming();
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

async function exportBytes(filter, toExt) {
  const to = DIR + '/export.' + toExt;
  const r = await ask('export', { to, filter, options: toExt === 'csv' ? '44,34,76,1' : '' });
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

async function leave(to) {
  try { if (modified && !readOnly) await saveNow(); } catch (e) { /* asked below */ }
  if ((modified || saving) && !readOnly && !confirm('Not saved to osada yet. Leave anyway?')) return;
  modified = saving = false;
  edit.stopped = true;
  closed();
  if (local) { window.close(); return; }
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

/* a file LibreOffice wrote on its own (its Export dialog): next to the one opened */
async function stored(url) {
  const p = decodeURIComponent(String(url || '').replace(/^file:\/\//, ''));
  if (!p || p === FILE || p.startsWith(DIR + '/out') || p.startsWith(DIR + '/export') || p.startsWith(DIR + '/theirs')) return;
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
    case 'thr_running': start(file); break;
    case 'modified':
      modified = !!d.on;
      if (modified && !firstChange) firstChange = Date.now();
      show();
      break;
    case 'stored': stored(d.url); break;
    case 'uno': fromLibreOffice(d.what); break;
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
const MACROS_KEY = () => 'osada.macros:' + (local ? 'local:' : loc + ':') + (q.get('path') || name);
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
  canvas.style.visibility = 'visible';
  window.dispatchEvent(new Event('resize'));
  $('loading').classList.add('asking');
  $('loading-text').textContent = why;
  canvas.focus();
}

async function start(file) {
  let f;
  try { f = await file; } catch (err) { stopLoading(err.message, 'bad'); return; }
  try { FS.mkdir(DIR); } catch (err) { /* there */ }
  FS.writeFile(FILE, f.bytes);
  const firstBase = keepBase(f.bytes);
  etag = f.etag;
  $('loading-text').textContent = `opening ${name}…`;
  let me = null;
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
  const r = await ask('open', { url: 'file://' + FILE, base: firstBase, look, ro: readOnly, macros, test: location.hash === '#test', user: me ? { name: me.username, mail: me.upn || '' } : null });
  clearTimeout(early);
  if (!r.ok) { stopLoading(`LibreOffice cannot open ${name}: ${r.error}`, 'bad'); return; }
  docKind = r.kind;
  opened();
  // share: the owner's (as in osada's file list; a file's own listing does not say whose it is)
  if (!local) call('GET', lsOf(segs.slice(0, -1))).then(l => { if (l && l.owner) $('share').hidden = false; }).catch(() => {});
  // the embedded window takes the canvas's size
  window.dispatchEvent(new Event('resize'));
  setTimeout(() => {
    $('loading').style.display = 'none';
    $('loading').classList.remove('asking');
    canvas.style.visibility = 'visible';
    ready = true;
    say(readOnly ? 'read only: you may not change it in osada (changes made elsewhere still come in)' : '', readOnly ? 'warn' : 'dim');
    $('saves').hidden = readOnly;
    canvas.focus();
  }, 1000);
}

// the tests' hook
// the tests' log: what the page did (saves, looks, merges), JSON-safe
const tlog = (...e) => { if (window.officeTest) window.officeTest.log.push(JSON.stringify([Date.now() % 100000, ...e], (k, v) => (typeof v === 'bigint' ? String(v) : v))); };
if (location.hash === '#test') window.officeTest = { ask, saveNow, present, merges: [], log: [], get state() { return { modified, saving, held, etag, ready, revealed, macros: macrosAsked, kind: docKind }; } };

$('saveas').onclick = () => saveAsDialog();
$('pdf').onclick = () => saveAsDialog('pdf');
$('print').onclick = () => printIt();
$('close').onclick = e => { e.preventDefault(); leave(backTo); };
$('view').onclick = e => { e.preventDefault(); leave($('view').href); };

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
  stopLoading('This page needs the headers Cross-Origin-Opener-Policy: same-origin and Cross-Origin-Embedder-Policy: require-corp (admin → web → its site → headers).', 'bad');
} else if ((!loc && !local) || !name) {
  stopLoading('Open a document from osada: its page in files, then "edit".', 'warn');
} else {
  const file = fetchFile();
  file.catch(() => {});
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
  fetch('soffice.js', { credentials: 'same-origin' }).then(r => (r.ok ? r.blob() : Promise.reject(new Error(r.status)))).then(blob => {
    Module.mainScriptUrlOrBlob = blob;
    begin(URL.createObjectURL(blob));
  }, () => begin('soffice.js'));
}

}
