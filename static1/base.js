/* What osada's app (app.js) and its page around the Craft editors (craft.js, Round 62) both use,
   and the parts written for the app's globals (share, versions). A plain script after util.js. */
'use strict';

const S = { me: null, page: null, url: '', seq: 0 };

/* ---- urls: /files/<loc>/<path>, /view/…, /edit/…; paths are /a/b ---- */
function encP(p) { const e = encPath(p); return e ? '/' + e : ''; }
const U = {
  files: (loc, p) => '/files/' + loc + '/' + encPath(p),
  view: (loc, p) => '/view/' + loc + encP(p),
  edit: (loc, p) => '/edit/' + loc + encP(p),
  raw: (loc, p) => '/api/raw/' + loc + encP(p),
  ls: (loc, p) => '/api/ls/' + loc + encP(p),
  du: (loc, p) => '/api/du/' + loc + encP(p),
  // earlier versions, from the backups (src/versions.rs)
  versions: (loc, p) => '/api/versions/' + loc + encP(p),
  snapLs: (snap, loc, p) => '/api/snap/' + snap + '/ls/' + loc + encP(p),
  snapRaw: (snap, loc, p) => '/api/snap/' + snap + '/raw/' + loc + encP(p),
  version: (snap, loc, p) => '/version/' + snap + '/' + loc + encP(p),
};
function absUrl(u) { return /^https?:\/\//.test(u) ? u : location.origin + u; }
function checkName(n) {
  if (!n || !n.trim()) return tx('a name is needed');
  if (n.includes('/')) return tx('no slashes in names');
  if (n === '.' || n === '..') return tx('not a usable name');
  return null;
}

/* PUT a body; JSON back, or an ApiError */
async function putRaw(url, body, headers) {
  let r;
  try {
    r = await fetch(url, { method: 'PUT', credentials: 'same-origin', headers: Object.assign({ 'x-shelf': '1' }, headers || {}), body });
  } catch (e) { throw new ApiError(tx('server unreachable'), 0); }
  let data = null;
  try { data = await r.json(); } catch (e) { /* not JSON */ }
  if (!r.ok) {
    if (r.status === 401 && window.onUnauthorized) window.onUnauthorized();
    throw new ApiError(txErr((data && data.error) || (r.status + ' ' + r.statusText)), r.status);
  }
  return data;
}

function field(label, input, cls) { return h('div', { class: 'field' + (cls ? ' ' + cls : '') }, h('label', { class: 'lbl', text: label }), input); }
function win(title, body, cls) {
  return h('section', { class: 'win' + (cls ? ' ' + cls : '') },
    h('div', { class: 'titlebar' }, h('span', { class: 'grip', text: '::' }), title), h('div', { class: 'body' }, body));
}
function btn(text, title, onclick, cls) { return h('button', { text, title: title || null, class: cls || null, onclick }); }
function genPassword() {
  const a = 'abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789';
  return Array.from(crypto.getRandomValues(new Uint32Array(16)), x => a[x % a.length]).join('');
}
function fmtDate(ts) { return ts ? fmtTime(ts).slice(0, 10) : ''; }
/* "home" is a word of the UI; storage keeps its own name */
function locName(x) { return x.loc === 'home' ? tx('home') : x.loc_name; }

/* Round 47: classification */
const CLASSES = ['', 'internal', 'restricted', 'confidential'];
const CLASS_LABEL = { '': 'not classified', internal: 'for internal use', restricted: 'restricted', confidential: 'confidential' };
const CLASS_RULE = { internal: 'for internal use: no public links', restricted: 'restricted: named people only (here or on other instances); not with everyone, no links',
  confidential: 'confidential: named people of this instance only' };
function classTag(c) { return c ? h('span', { class: 'tag cls cls-' + c, text: tx(CLASS_LABEL[c]), title: tx(CLASS_RULE[c]) }) : null; }

/* ---- the Craft editors (Round 62, src/osada1/craft.rs) ----
   WordCraft, GridCraft and DeckCraft open docx, xlsx and pptx, for several people at once; whatever
   else there is (ODF, macros, the old formats) stays with LibreOffice. Gives the editor's entry of
   /api/me for a file's name, or null. `osada.craft` = off (settings): LibreOffice for all of them. */
function craftFor(name) {
  const c = S.me && S.me.craft;
  if (!c) return null;
  try { if (localStorage.getItem('osada.craft') === 'off') return null; } catch (e) { /* storage off */ }
  const e = extOf(baseName(name));
  for (const k in c.apps) if (c.apps[k].ext === e) return craftRuns() ? c.apps[k] : null;
  return null;
}
/* this browser can: it draws with WebGL 2 (or WebGPU) and runs WebAssembly */
let craftCan = null;
function craftRuns() {
  if (craftCan !== null) return craftCan;
  try {
    const c = document.createElement('canvas'), gl = c.getContext('webgl2');
    craftCan = typeof WebAssembly === 'object' && (!!navigator.gpu || !!gl);
    if (gl) { const x = gl.getExtension('WEBGL_lose_context'); if (x) x.loseContext(); }
  } catch (e) { craftCan = false; }
  return craftCan;
}

/* the documents changed here without a connection that osada has not got yet (craft.js keeps them):
   [{ loc, path, name, at }] */
const craftUnsent = () => craftKept().then(l => l.filter(d => d.pending));
/* and all it keeps, which open without one too */
async function craftKept() {
  if (!S.me || !window.indexedDB) return [];
  try {
    const d = await new Promise((ok, no) => {
      const r = indexedDB.open('osada-craft', 1);
      r.onupgradeneeded = () => r.result.createObjectStore('docs', { keyPath: 'key' });
      r.onsuccess = () => ok(r.result);
      r.onerror = () => no(r.error);
    });
    try {
      return await new Promise((ok, no) => {
        const out = [], r = d.transaction('docs').objectStore('docs').openCursor();
        r.onsuccess = () => {
          const c = r.result;
          if (!c) { ok(out); return; }
          if (c.value.user === S.me.id) out.push({ pending: !!c.value.pending, loc: c.value.loc, path: c.value.path, name: c.value.name || baseName(c.value.path), at: c.value.at });
          c.continue();
        };
        r.onerror = () => no(r.error);
      });
    } finally { d.close(); }
  } catch (e) { return []; }
}

/* a file for oneself alone, for some days (src/osada1/checkout.rs). Whether it is now */
async function checkOutDialog(at, name) {
  const days = h('input', { type: 'number', min: 1, max: 90, value: '14', class: 'num' });
  const n = await dialog({
    title: tx('check out {name}', { name }),
    body: [h('p', { text: tx('Only you can write it for as long as you have it, on this device also without a connection. The others read it, and see that you have it and until when.') }),
      field(tx('days'), days)],
    buttons: [{ label: tx('cancel'), value: null }, { label: tx('check out'), primary: true, value: () => parseInt(days.value, 10) || 14 }],
  });
  if (!n) return false;
  try { await api('POST', '/api/checkout', { ...at, days: n }); } catch (e) {
    // somebody writes it just now, in the same live document: what they wrote is in it
    if (e.status !== 423) throw e;
    const who = /^locked: (.+) has it open in osada/.exec(e.message || '');
    if (!who || !(await confirmBox(tx('somebody is in it'), tx('{user} has it open now. check it out anyway? {user} can only read it from then on; what is written until now is in it', { user: who[1] }), tx('check out'), true))) { if (who) return false; throw e; }
    await api('POST', '/api/checkout', { ...at, days: n, force: true });
  }
  toast(tx('checked out for {n} days', { n }));
  return true;
}
