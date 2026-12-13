/* osada desktop: osada in a window of its own; its files opened on this computer as the person
   chooses, per file type and per file (Round 40):

     in osada         osada's office (LibreOffice, everyone in the file at once, as in a browser),
                      or osada's page of the file, in a window here; LibreOffice's files from this
                      computer, not over the network (lib/engine.js)
     in a program     one the person picks among those that open the type (their .desktop files)
     as the system    the system's choice for the type (xdg-open)

   A file opened in a program is locked on osada while it is open there; its saves go up at once
   (lib/opened.js). Someone else having it (a lock, or editing it in osada) is said first: open it
   read only, open a copy of it, or (osada's office) join them. osada desktop also puts osada into
   GNOME Files (WebDAV, lib/filesmount.js), and opens files on this computer in osada's office
   (Round 28: osada-desktop FILE…).

     osada-desktop                 your osada (the server set on the start page), else the start page
     osada-desktop FILE...         each file in the office (also --office FILE...)
     osada-desktop --background    what the session's autostart runs: Files, and saves not up yet

   The app's own pages are osada-app://app/ (start, open files, settings, open with) and
   osada-app://office/ (the office for files on this computer), served with the headers
   LibreOffice's threads need. */
'use strict';

const { app, BrowserWindow, Menu, Notification, dialog, ipcMain, protocol, shell } = require('electron');
const fs = require('fs');
const fsp = fs.promises;
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { Readable } = require('stream');
const cfg = require('./lib/config');
const apps = require('./lib/apps');
const remote = require('./lib/remote');
const opened = require('./lib/opened');
const engine = require('./lib/engine');
const filesmount = require('./lib/filesmount');
const sync = require('./lib/sync');

const { config } = cfg;
const SCHEME = 'osada-app';
const VERSION = require('./package.json').version;
// LibreOffice draws with WebGL: where the GPU is not allowed (a VM, a remote desktop, no driver),
// Chromium's software WebGL instead of none (none stops LibreOffice's threads)
app.commandLine.appendSwitch('enable-unsafe-swiftshader');
protocol.registerSchemesAsPrivileged([
  { scheme: SCHEME, privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true, stream: true } },
  // osada's pages allow only their own origin (CSP connect-src 'self'): LibreOffice's files from the
  // app (only those, lib/engine.js) are let through
  { scheme: engine.SCHEME, privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true, stream: true, bypassCSP: true } },
]);

const HERE = __dirname;
const ROOTS = { app: path.join(HERE, 'ui'), office: path.join(HERE, 'office') };
engine.init(ROOTS.office);
const OFFICE_TYPES = ['odt', 'ott', 'ods', 'ots', 'odp', 'otp', 'odg', 'otg', 'docx', 'docm', 'dotx', 'doc', 'dot', 'rtf', 'xlsx', 'xlsm', 'xltx', 'xls', 'xlt', 'pptx', 'pptm', 'potx', 'ppt', 'pps', 'csv', 'txt'];
// the kinds osada's office edits (app.js kindOf)
const OFFICE_KINDS = new Set(['doc', 'sheet', 'slides']);

/* a question with buttons; under test (OSADA_DESKTOP_TEST=1, OSADA_TEST_ANSWERS: a file with the
   buttons' texts, one a line, taken in order) answered from that file */
function question(parent, opts) {
  const f = process.env.OSADA_DESKTOP_TEST === '1' && process.env.OSADA_TEST_ANSWERS;
  if (f) {
    let lines = [];
    try { lines = fs.readFileSync(f, 'utf8').split('\n').filter(Boolean); } catch (e) { /* none */ }
    const a = lines.shift() || '';
    try { fs.writeFileSync(f, lines.join('\n') + (lines.length ? '\n' : '')); } catch (e) { /* read only */ }
    const i = (opts.buttons || []).indexOf(a);
    console.log(`osada desktop test: asked "${opts.message}" [${(opts.buttons || []).join(', ')}]: ${a || '(none)'}`);
    return Promise.resolve({ response: i >= 0 ? i : (opts.cancelId || 0) });
  }
  return dialog.showMessageBox(parent || undefined, opts);
}

/* Round 46: a menu at the pointer (closed: closed()); under test (OSADA_TEST_MENU: a file with the
   items' labels, one a line, taken in order) the item of that label is clicked, the menu logged */
function popupMenu(tpl, win, closed) {
  const f = process.env.OSADA_DESKTOP_TEST === '1' && process.env.OSADA_TEST_MENU;
  if (f) {
    let lines = [];
    try { lines = fs.readFileSync(f, 'utf8').split('\n').filter(Boolean); } catch (e) { /* none */ }
    const a = lines.shift() || '';
    try { fs.writeFileSync(f, lines.join('\n') + (lines.length ? '\n' : '')); } catch (e) { /* read only */ }
    const flat = [];
    const walk = l => l.forEach(i => { if (i.submenu) walk(i.submenu); else if (i.label) flat.push(i); });
    walk(tpl);
    console.log(`osada desktop test: menu [${flat.map(i => i.label + (i.enabled === false ? ' (off)' : '')).join(' | ')}]: ${a || '(none)'}`);
    const it = flat.find(i => i.label === a && i.enabled !== false);
    if (it && it.click) it.click(); else closed();
    return;
  }
  // (the item's click comes after the menu's close on some desktops)
  Menu.buildFromTemplate(tpl).popup({ window: win || undefined, callback: () => setTimeout(closed, 500) });
}

function notify(body) {
  console.log('osada desktop:', body);
  try { if (Notification.isSupported()) new Notification({ title: 'osada', body }).show(); } catch (e) { /* no notifications */ }
}

/* ---- the app's pages ---- */
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.wasm': 'application/wasm', '.data': 'application/octet-stream',
  '.css': 'text/css; charset=utf-8', '.svg': 'image/svg+xml', '.json': 'application/json', '.metadata': 'application/json', '.png': 'image/png' };
async function serve(req) {
  const u = new URL(req.url);
  const root = ROOTS[u.host];
  if (!root) return new Response('not here', { status: 404 });
  let rel = decodeURIComponent(u.pathname).replace(/^\/+/, '');
  if (!rel || rel.endsWith('/')) rel += 'index.html';
  const file = path.normalize(path.join(root, rel));
  if (!file.startsWith(root + path.sep)) return new Response('not here', { status: 404 });
  let st;
  try { st = await fsp.stat(file); } catch (e) { return new Response('not here', { status: 404 }); }
  if (!st.isFile()) return new Response('not here', { status: 404 });
  return new Response(Readable.toWeb(fs.createReadStream(file)), {
    headers: {
      'content-type': TYPES[path.extname(file)] || 'application/octet-stream',
      'content-length': String(st.size),
      'cross-origin-opener-policy': 'same-origin',
      'cross-origin-embedder-policy': 'require-corp',
      'cross-origin-resource-policy': 'same-origin',
      'cache-control': 'no-cache',
    },
  });
}

/* who may ask: osada's own pages (the server's origin) or the app's */
function fromServer(e) {
  try { return !!config.server && new URL(e.senderFrame.url).origin === new URL(config.server).origin; } catch (err) { return false; }
}
function fromApp(e) {
  try { return new URL(e.senderFrame.url).protocol === SCHEME + ':'; } catch (err) { return false; }
}
function guard(check, fn) {
  return (e, ...a) => { if (!check(e)) throw new Error('not allowed from this page'); return fn(e, ...a); };
}

/* ---- files on this computer, for the office windows: a token each (Round 28) ---- */
const files = new Map();
function tokenFor(p) {
  for (const [t, f] of files) if (f === p) return t;
  const t = crypto.randomBytes(12).toString('hex');
  files.set(t, p);
  return t;
}
const fileOf = t => { const f = files.get(t); if (!f) throw new Error('not a file opened here'); return f; };
const etagOf = st => `"${Math.floor(st.mtimeMs)}-${st.size}"`;
async function writeAtomic(file, bytes) {
  const tmp = path.join(path.dirname(file), `.${path.basename(file)}.osada-${process.pid}`);
  await fsp.writeFile(tmp, Buffer.from(bytes));
  try { const st = await fsp.stat(file); await fsp.chmod(tmp, st.mode & 0o7777); } catch (e) { /* a new one */ }
  await fsp.rename(tmp, file);
}
ipcMain.handle('local:read', guard(fromApp, async (_e, t) => {
  const f = fileOf(t);
  const [bytes, st] = await Promise.all([fsp.readFile(f), fsp.stat(f)]);
  return { bytes: new Uint8Array(bytes), etag: etagOf(st) };
}));
ipcMain.handle('local:stat', guard(fromApp, async (_e, t) => ({ etag: etagOf(await fsp.stat(fileOf(t))) })));
ipcMain.handle('local:write', guard(fromApp, async (_e, t, bytes, ifMatch) => {
  const f = fileOf(t);
  if (ifMatch && ifMatch !== '*') {
    let cur = null;
    try { cur = etagOf(await fsp.stat(f)); } catch (e) { cur = null; }
    if (cur !== ifMatch) return { status: 412, ok: false, error: 'changed on disk meanwhile' };
  }
  try {
    await writeAtomic(f, bytes);
    return { status: 200, ok: true, data: { etag: etagOf(await fsp.stat(f)) } };
  } catch (e) { return { status: 500, ok: false, error: e.message }; }
}));
ipcMain.handle('local:writeNext', guard(fromApp, async (_e, t, name, bytes, overwrite) => {
  const f = fileOf(t);
  const base = path.basename(String(name || ''));
  if (!base || base.startsWith('.')) return { status: 400, ok: false, error: 'no such name' };
  const to = path.join(path.dirname(f), base);
  if (!overwrite && fs.existsSync(to)) return { status: 409, ok: false, error: `${base} is there already` };
  try { await writeAtomic(to, bytes); return { status: 201, ok: true, data: {} }; } catch (e) { return { status: 500, ok: false, error: e.message }; }
}));
ipcMain.handle('local:user', guard(fromApp, async () => {
  let name = os.userInfo().username;
  try {
    const line = fs.readFileSync('/etc/passwd', 'utf8').split('\n').find(l => l.startsWith(name + ':'));
    const gecos = line && line.split(':')[4].split(',')[0];
    if (gecos) name = gecos;
  } catch (e) { /* the login name then */ }
  return { username: name, upn: '' };
}));

/* ---- windows ---- */
const preload = n => path.join(HERE, n);

function officeWindow(file) {
  const abs = path.resolve(file);
  if (!fs.existsSync(abs)) { dialog.showErrorBox('osada', `${abs}: no such file`); return null; }
  cfg.remember(abs);
  const w = new BrowserWindow({
    width: 1400, height: 900, title: path.basename(abs) + ' · office', show: false,
    webPreferences: { preload: preload('preload-office.js'), contextIsolation: true, sandbox: true },
  });
  // Round 41: the office takes the whole screen
  w.maximize();
  w.show();
  // LibreOffice has its menus: none of the app's, so that its keys (ctrl+c, ctrl+s, …) reach it
  w.setMenu(null);
  const q = new URLSearchParams({ local: tokenFor(abs), path: '/' + path.basename(abs) });
  // OSADA_DESKTOP_TEST=1: the office page's test hook (desktop/test_desktop.js)
  w.loadURL(`${SCHEME}://office/index.html?${q}${process.env.OSADA_DESKTOP_TEST === '1' ? '#test' : ''}`);
  w.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('blob:')) return { action: 'allow' };
    if (/^https?:/.test(url)) shell.openExternal(url);
    return { action: 'deny' };
  });
  return w;
}

const inside = url => { try { return !!config.server && new URL(url).origin === new URL(config.server).origin; } catch (e) { return false; } };

/* Round 41: osada's office page for a file (office.js: ?loc=…&path=…), not one held in a frame */
const OFFICE_EXT = /\.(od[tsgp]|ot[tsgp]|docx?|docm|dotx?|rtf|xlsx?|xlsm|xltx?|pptx?|pptm|potx|pps|fodt|fods|fodp)$/i;
function officePage(to) {
  try {
    const u = new URL(to);
    return inside(to) && u.pathname.startsWith('/web/') && u.searchParams.has('loc') && u.searchParams.has('path') && !u.searchParams.has('embed') ? u : null;
  } catch (e) { return null; }
}
/* an office page the server window was going to: as the settings say (a program, the system), else
   in a window of its own; the server window back to the folder when it was a file's page */
function officeElsewhere(w, u) {
  const p = u.searchParams.get('path') || '';
  const name = p.split('/').filter(Boolean).pop() || 'file';
  const req = { loc: u.searchParams.get('loc') || '', path: p, name, kind: OFFICE_EXT.test(name) ? 'doc' : '', office: u.pathname };
  const how = choiceFor(req);
  // Round 43: the page asked to read it (ro=1): a program gets a read-only copy
  req.ro = u.searchParams.get('ro') === '1';
  // Round 46: "ask each time" asks here too (it was taken for nothing set: osada's office)
  if (how && how.how === 'ask') openRemote(req, w, true).catch(err => failed(err, w));
  else if (how && how.how !== 'osada' && cfg.unseal(config.pw)) openInProgram(req, how, w, 0).catch(err => failed(err, w));
  else osadaWindow(u.href + (process.env.OSADA_DESKTOP_TEST === '1' && !u.hash ? '#test' : ''), { title: name, doc: true, office: true });
  const back = u.searchParams.get('back') || '';
  try {
    if (new URL(w.webContents.getURL()).pathname.startsWith('/view/') && /^\/[^/\\]/.test(back)) w.webContents.loadURL(new URL(config.server).origin + back);
  } catch (e) { /* stays */ }
}

/* a window of osada's (its pages with the app's bridge: window.OsadaDesktop); Round 41: maximized */
function osadaWindow(url, opts = {}) {
  const w = new BrowserWindow({ width: opts.width || 1400, height: opts.height || 920, title: opts.title || 'osada', show: false,
    webPreferences: { preload: preload('preload-server.js'), contextIsolation: true, sandbox: true } });
  w.maximize();
  if (opts.show !== false) w.show();
  w.loadURL(url);
  w.webContents.on('will-navigate', (e, to) => {
    if (!inside(to)) { e.preventDefault(); shell.openExternal(to); return; }
    // a document's window: its office going back to the files closes it
    if (opts.doc && new URL(to).pathname.startsWith('/files/')) { e.preventDefault(); w.close(); return; }
    // Round 41: the office's window ends with the office (closing the file goes back to where it was
    // opened from: the file's page, which here would hold another office in a frame); osada's other
    // pages open in the main window
    if (opts.office && !officePage(to)) {
      e.preventDefault();
      if (!new URL(to).pathname.startsWith('/view/')) { const m = serverWindow(); if (m && m.webContents) m.webContents.loadURL(to); }
      w.close();
      return;
    }
    // the office for a file: a window of its own, the whole screen (not this one, with the app's menu)
    const u = !opts.doc && officePage(to);
    if (u) { e.preventDefault(); officeElsewhere(w, u); }
  });
  w.webContents.setWindowOpenHandler(({ url: to }) => {
    const u = officePage(to);
    if (u) { officeElsewhere(w, u); return { action: 'deny' }; }
    if (to.startsWith('blob:') || inside(to)) return { action: 'allow', overrideBrowserWindowOptions: { width: 1300, height: 900, webPreferences: { preload: preload('preload-server.js'), contextIsolation: true, sandbox: true } } };
    if (/^(https?|mailto):/.test(to)) shell.openExternal(to);
    return { action: 'deny' };
  });
  if (opts.doc) w.setMenu(null);
  return w;
}

let serverWin = null, startWin = null, filesWin = null, settingsWin = null;
function serverWindow() {
  if (!config.server) return startWindow();
  if (serverWin && !serverWin.isDestroyed()) { serverWin.show(); serverWin.focus(); return serverWin; }
  serverWin = osadaWindow(new URL(config.server).origin + '/files/home/');
  serverWin.webContents.on('did-finish-load', () => { if (serverWin && !serverWin.isDestroyed()) pair(serverWin).catch(() => {}); });
  serverWin.on('closed', () => { serverWin = null; });
  return serverWin;
}
function appWindow(page, w, h, existing, set) {
  if (existing && !existing.isDestroyed()) { existing.show(); existing.focus(); return existing; }
  const win = new BrowserWindow({ width: w, height: h, title: 'osada', webPreferences: { preload: preload('preload-app.js'), contextIsolation: true, sandbox: true } });
  win.setMenu(null);
  win.loadURL(`${SCHEME}://app/${page}`);
  win.on('closed', () => set(null));
  set(win);
  return win;
}
function startWindow() {
  if (startWin && !startWin.isDestroyed()) { startWin.focus(); return startWin; }
  startWin = new BrowserWindow({ width: 760, height: 640, title: 'osada', webPreferences: { preload: preload('preload-start.js'), contextIsolation: true, sandbox: true } });
  startWin.setMenu(null);
  startWin.loadURL(`${SCHEME}://app/start.html`);
  startWin.on('closed', () => { startWin = null; });
  return startWin;
}
const filesWindow = () => appWindow('files.html', 720, 420, filesWin, w => { filesWin = w; });
const settingsWindow = () => appWindow('settings.html', 900, 760, settingsWin, w => { settingsWin = w; });

async function pickFile(parent) {
  const r = await dialog.showOpenDialog(parent || undefined, {
    title: 'open in the office', properties: ['openFile', 'multiSelections'],
    filters: [{ name: 'documents, spreadsheets, presentations', extensions: OFFICE_TYPES }, { name: 'all files', extensions: ['*'] }],
  });
  if (!r.canceled) r.filePaths.forEach(officeWindow);
}

/* ---- pairing: a desktop / WebDAV password of this computer's own, made through the signed-in
   window (its cookie; the page's fetch) ---- */
let pairing = false, pairChecked = false;
async function pair(win) {
  if (pairing || !config.server || !inside(win.webContents.getURL())) return;
  if (cfg.unseal(config.pw)) {
    if (pairChecked) return;
    pairChecked = true;
    try { await remote.me(); return; } catch (e) { if (e.status !== 401) return; config.pw = ''; cfg.save(); }
  }
  pairing = true;
  try {
    const name = `osada desktop on ${os.hostname()}`;
    const r = await win.webContents.executeJavaScript(`(async () => {
      const me = await fetch('/api/me', { credentials: 'same-origin' });
      if (!me.ok) return null;
      const r = await fetch('/api/account/dav-passwords', { method: 'POST', credentials: 'same-origin',
        headers: { 'x-shelf': '1', 'content-type': 'application/json' }, body: JSON.stringify({ name: ${JSON.stringify(name)} }) });
      return r.ok ? r.json() : null;
    })()`, true);
    if (r && r.password) {
      config.user = r.user;
      config.pw = cfg.seal(r.password);
      pairChecked = true;
      cfg.save();
      notify(`this computer is paired with osada as ${r.user}`);
      if (config.files) filesOn(true).catch(e => notify(`osada in Files: ${e.message}`));
    }
  } catch (e) { /* not signed in yet */ } finally { pairing = false; }
}

/* Round 57: a WebDAV password of its own for another program on this computer (osada-sync), made
   through the signed-in osada window as pairing does: { user, password } */
async function davPassword(name) {
  if (!config.server) throw new Error('set your osada first (above)');
  if (!serverWin || serverWin.isDestroyed()) serverWindow();
  const wc = serverWin.webContents;
  if (wc.isLoading()) await new Promise(r => wc.once('did-stop-loading', r));
  const r = inside(wc.getURL()) ? await wc.executeJavaScript(`(async () => {
    const me = await fetch('/api/me', { credentials: 'same-origin' });
    if (!me.ok) return null;
    const r = await fetch('/api/account/dav-passwords', { method: 'POST', credentials: 'same-origin',
      headers: { 'x-shelf': '1', 'content-type': 'application/json' }, body: JSON.stringify({ name: ${JSON.stringify(name)} }) });
    return r.ok ? r.json() : null;
  })()`, true).catch(() => null) : null;
  if (!r || !r.password || !r.user) throw new Error('sign in to osada in the app\'s window first, then try again');
  return r;
}

/* ---- opening osada's files on this computer ---- */
const fileKey = (loc, p) => `${config.server}\n${loc}\n${p}`;
const encP = p => '/' + remote.enc(p);
function choiceFor(req) {
  return config.open.files[fileKey(req.loc, req.path)] || config.open.types[apps.extOf(req.name)] || null;
}
const clock = t => new Date(t * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

/* which way: asked in a window of its own (openwith.html) */
const asking = new Map();
let askN = 0;
function askHow(parent, data) {
  return new Promise(resolve => {
    const n = ++askN;
    asking.set(n, { data, resolve });
    const w = new BrowserWindow({ width: 680, height: 620, minWidth: 520, minHeight: 480, resizable: true, title: `open ${data.name}`, parent: parent || undefined, modal: !!parent,
      webPreferences: { preload: preload('preload-app.js'), contextIsolation: true, sandbox: true } });
    w.setMenu(null);
    w.loadURL(`${SCHEME}://app/openwith.html?n=${n}`);
    w.on('closed', () => { const a = asking.get(n); if (a) { asking.delete(n); a.resolve(null); } });
    asking.get(n).win = w;
  });
}
ipcMain.handle('ow:init', guard(fromApp, (_e, n) => { const a = asking.get(+n); return a ? a.data : null; }));
ipcMain.handle('ow:choose', guard(fromApp, (_e, n, choice) => {
  const a = asking.get(+n);
  if (!a) return;
  asking.delete(+n);
  a.resolve(choice);
  if (a.win && !a.win.isDestroyed()) a.win.close();
}));

function choicesOf(req) {
  const mime = apps.mimeOf(req.name);
  const t = apps.forType(mime);
  return { name: req.name, ext: apps.extOf(req.name), mime, osada: true, office: OFFICE_KINDS.has(req.kind) && !!req.office,
    apps: t.apps, def: t.def, current: (c => c && c.how !== 'ask' ? c : null)(choiceFor(req)) };
}

async function openRemote(req, parent, force) {
  if (!cfg.unseal(config.pw)) {
    question(parent, { type: 'info', buttons: ['OK'], message: 'Sign in to osada in this app first', detail: 'Once signed in, this computer pairs itself with osada (a desktop password of its own, in osada\'s settings).' });
    return;
  }
  let how = force ? null : choiceFor(req);
  // Round 41: nothing set: an office file in osada's office, anything else as the system does
  // (its settings); the question only when asked for ("open with…") or (Round 46) set: "ask each time"
  if (!how && !force) how = OFFICE_KINDS.has(req.kind) && req.office ? { how: 'osada' } : { how: 'system' };
  if (how && how.how === 'ask') how = null;
  if (!how) {
    const c = await askHow(parent, choicesOf(req));
    if (!c) return;
    how = { how: c.how, app: c.app || '', appName: c.appName || '' };
    if (c.remember === 'file') config.open.files[fileKey(req.loc, req.path)] = Object.assign({ name: req.name }, how);
    if (c.remember === 'type' && apps.extOf(req.name)) config.open.types[apps.extOf(req.name)] = how;
    if (c.remember) cfg.save();
  }
  if (how.how === 'osada') return openInOsada(req, req.ro);
  return openInProgram(req, how, parent, 0);
}

/* what a file's click does in osada desktop (app.js): its setting, else osada's office for office
   files; null: osada's page as in a browser */
function howFor(req) {
  const c = choiceFor(req);
  // Round 46: "ask each time": handed to the app (desk:open), which asks; 'program' for osada's
  // pages before 0.3.22, which hand over only 'program' | 'system' | 'osada'
  if (c && c.how === 'ask') return 'program';
  if (c) return c.how;
  return OFFICE_KINDS.has(req.kind) && req.office ? 'osada' : null;
}

function openInOsada(req, ro) {
  const origin = new URL(config.server).origin;
  const folder = req.path.split('/').filter(Boolean).slice(0, -1).join('/');
  const url = OFFICE_KINDS.has(req.kind) && req.office
    ? new URL(req.office, origin).href + '?' + new URLSearchParams({ loc: req.loc, path: req.path, ...(ro ? { ro: '1', via: 'view', ...(req.write ? { w: '1' } : {}) } : {}), back: `/files/${req.loc}/${remote.enc(folder)}` })
    : `${origin}/view/${req.loc}${encP(req.path)}?page=1`;
  // OSADA_DESKTOP_TEST=1: the office page's test hook (desktop/test_open.js)
  osadaWindow(url + (process.env.OSADA_DESKTOP_TEST === '1' ? '#test' : ''), { title: req.name, doc: true, office: OFFICE_KINDS.has(req.kind) && !!req.office });
}

async function openInProgram(req, how, parent, round) {
  const entry = how.how === 'program' ? apps.byId(how.app) : null;
  const def = how.how === 'system' ? apps.defaultFor(apps.mimeOf(req.name)) : null;
  const appName = entry ? entry.name : how.how === 'program' ? (how.appName || how.app) : (def ? def.name : 'the system\'s program');
  const already = opened.find(config.server, req.loc, req.path);
  if (already) { await opened.again(already.id); filesWindow(); return; }
  const who = await remote.who(req.loc, req.path);
  // Round 43: opened to read (a click on it): a read-only copy, no lock, no question
  let mode = who.write && !req.ro ? 'edit' : 'read';
  const others = [];
  if (who.lock) others.push(who.lock.mine ? `you, in ${who.lock.app}` : `${who.lock.user}, in ${who.lock.app} (since ${clock(who.lock.since)})`);
  for (const o of who.open || []) if (!o.me && !o.view) others.push(`${o.user}, in osada (since ${clock(o.since)})`);
  if (mode === 'edit' && (others.length || round > 0)) {
    const join = OFFICE_KINDS.has(req.kind) && !!req.office && !who.lock;
    const buttons = ['Open read only', 'Open a copy', ...(join ? ['Join them in osada'] : []), 'Cancel'];
    const r = await question(parent, {
      type: 'info', title: req.name, message: `${who.name} is open`,
      detail: `${others.join('\n') || 'Someone else took it just now.'}\n\nOpen it read only, or a copy of it to change${join ? ', or join them in osada\'s office (everyone in it at once)' : ''}?`,
      buttons, defaultId: 0, cancelId: buttons.length - 1,
    });
    const b = buttons[r.response];
    if (b === 'Cancel') return;
    if (b === 'Join them in osada') return openInOsada(req);
    if (b === 'Open a copy') return openCopy(req, how, who, parent);
    mode = 'read';
  }
  let token = '';
  if (mode === 'edit') {
    const l = await remote.lock(who.href, appName, opened.LOCK_SECS);
    if (l.held) return round < 2 ? openInProgram(req, how, parent, round + 1) : undefined;
    token = l.token;
  }
  let file;
  try { file = await remote.get(who.href); } catch (e) { if (token) await remote.unlock(who.href, token).catch(() => {}); throw e; }
  await opened.begin({ loc: req.loc, path: req.path, name: who.name, href: who.href, mode, how: how.how, appId: entry ? entry.id : '', appName, token, etag: file.etag, bytes: file.bytes });
  if (!who.write) notify(`${who.name}: read only (shared with you to look at)`);
  if (!filesWin || filesWin.isDestroyed()) filesWindow().showInactive();
}

/* a copy of it next to it (in the home when that folder is not to be written), opened to edit */
async function openCopy(req, how, who, parent) {
  const name = who.name, dot = name.lastIndexOf('.');
  const stem = dot > 0 ? name.slice(0, dot) : name, ext = dot > 0 ? name.slice(dot) : '';
  const loc = who.write ? req.loc : 'home';
  const folder = who.write ? req.path.split('/').filter(Boolean).slice(0, -1).join('/') : '';
  for (let k = 1; k < 30; k++) {
    const cname = `${stem} (copy${k > 1 ? ' ' + k : ''})${ext}`;
    const p = (folder ? folder + '/' : '') + cname;
    const st = await remote.copy(who.href, remote.href(loc, p));
    if (st === 412) continue;
    if (st !== 201 && st !== 204) throw new Error(`a copy of ${name}: osada answered ${st}`);
    return openInProgram({ ...req, loc, path: p, name: cname }, how, parent, 0);
  }
  throw new Error(`no free name for a copy of ${name}`);
}

function failed(e, parent) {
  const msg = e && e.status === 401 ? 'osada no longer knows this computer\'s password: sign in again in osada desktop.' : (e && e.message) || String(e);
  question(parent, { type: 'error', buttons: ['OK'], message: 'osada desktop', detail: msg });
}

/* ---- the bridge for osada's pages (preload-server.js) ---- */
ipcMain.handle('desk:open', guard(fromServer, async (e, req) => {
  const r = { loc: String(req.loc || ''), path: String(req.path || ''), name: String(req.name || ''), kind: String(req.kind || ''), office: String(req.office || ''),
    ro: !!req.ro, write: !!req.write };
  if (!r.loc || !r.path || !r.name) throw new Error('no file');
  const parent = BrowserWindow.fromWebContents(e.sender);
  try { await openRemote(r, parent, !!req.ask); } catch (err) { failed(err, parent); }
}));
/* Round 46: the right-click menu of osada's file list. The page sends its items (top: open, edit;
   rest: download, rename, …; {sep: true}; {label, sub: [items]}), their texts, and for one file the
   file: after the top ones the ways to open it here (osada's office or page, each program for its
   type, the system's, open with…), done here; what the page is to do comes back (an item's id),
   else ''. */
const MENU_MAX = 40;
function pageItems(list, end) {
  return (Array.isArray(list) ? list : []).slice(0, MENU_MAX).filter(it => it && typeof it === 'object').map(it =>
    it.sep ? { type: 'separator' }
      : Array.isArray(it.sub) ? { label: String(it.label || '').slice(0, 80), enabled: it.enabled !== false, submenu: pageItems(it.sub, end) }
        : { label: String(it.label || it.id || '').slice(0, 80), enabled: it.enabled !== false, click: () => end(String(it.id || '')) });
}
function openItems(f, parent, t, end) {
  const go = fn => () => { end(''); Promise.resolve().then(fn).catch(err => failed(err, parent)); };
  const paired = !!cfg.unseal(config.pw);
  const office = OFFICE_KINDS.has(f.kind) && !!f.office;
  const ty = apps.forType(apps.mimeOf(f.name));
  return [
    { label: office ? t.office : t.page, click: go(() => openInOsada(f)) },
    ...ty.apps.slice(0, 12).map(a => ({ label: t.app.replace('{app}', a.name), enabled: paired, click: go(() => openInProgram(f, { how: 'program', app: a.id, appName: a.name }, parent, 0)) })),
    { label: t.system + (ty.def ? ` (${ty.def.name})` : ''), enabled: paired, click: go(() => openInProgram(f, { how: 'system' }, parent, 0)) },
    { label: t.with, click: go(() => openRemote(f, parent, true)) },
  ];
}
ipcMain.handle('desk:menu', guard(fromServer, (e, req) => new Promise(resolve => {
  req = req && typeof req === 'object' ? req : {};
  const parent = BrowserWindow.fromWebContents(e.sender);
  let done = false;
  const end = v => { if (!done) { done = true; resolve(v); } };
  const t = { office: 'open in osada\'s office', page: 'open on osada\'s page', app: 'open in {app}', system: 'open as the system does', with: 'open with…', settings: 'osada desktop settings' };
  for (const k of Object.keys(t)) if (req.texts && typeof req.texts[k] === 'string' && req.texts[k]) t[k] = req.texts[k].slice(0, 80);
  const q = req.file && typeof req.file === 'object' ? req.file : null;
  const f = q && q.loc && q.path && q.name ? { loc: String(q.loc), path: String(q.path), name: String(q.name), kind: String(q.kind || ''), office: String(q.office || ''), write: !!q.write, ro: false } : null;
  const tpl = pageItems(req.top, end);
  const add = list => { if (!list.length) return; if (tpl.length) tpl.push({ type: 'separator' }); tpl.push(...list); };
  if (f) add(openItems(f, parent, t, end));
  add(pageItems(req.rest, end));
  add([{ label: t.settings, click: () => { end(''); settingsWindow(); } }]);
  popupMenu(tpl, parent, () => end(''));
})));
ipcMain.handle('desk:how', guard(fromServer, (_e, req) => howFor({ loc: String(req.loc || ''), path: String(req.path || ''), name: String(req.name || ''), kind: String(req.kind || ''), office: String(req.office || '') })));
ipcMain.handle('desk:settings', guard(fromServer, () => { settingsWindow(); }));
ipcMain.handle('desk:engine', guard(fromServer, (_e, siteUrl, sums) => {
  if (!inside(siteUrl)) return '';
  return engine.engineFor(String(siteUrl), String(sums || '')).catch(() => '');
}));
ipcMain.on('desk:version', e => { e.returnValue = VERSION; });

/* ---- the app's windows: open files, settings ---- */
ipcMain.handle('of:list', guard(fromApp, () => opened.snapshot()));
ipcMain.handle('of:done', guard(fromApp, (_e, id) => opened.done(String(id))));
ipcMain.handle('of:again', guard(fromApp, (_e, id) => opened.again(String(id))));
ipcMain.handle('of:show', guard(fromApp, (_e, id) => opened.show(String(id))));
ipcMain.handle('of:osada', guard(fromApp, () => { serverWindow(); }));
ipcMain.handle('of:settings', guard(fromApp, () => { settingsWindow(); }));

ipcMain.handle('set:get', guard(fromApp, () => ({
  version: VERSION, server: config.server, user: config.user, paired: !!cfg.unseal(config.pw), host: os.hostname(),
  types: config.open.types,
  files: Object.entries(config.open.files).filter(([k]) => k.startsWith(config.server + '\n')).map(([k, v]) => {
    const [, loc, p] = k.split('\n');
    return { key: k, loc, path: p, name: v.name || p.split('/').pop(), how: v.how, appName: v.appName || '' };
  }),
  filesOn: !!config.files, filesUri: config.server && config.user ? filesmount.uri() : '', autostart: !!config.autostart,
})));
ipcMain.handle('set:apps', guard(fromApp, (_e, ext) => {
  const mime = apps.mimeOf('x.' + String(ext || ''));
  return Object.assign({ mime }, apps.forType(mime));
}));
ipcMain.handle('set:type', guard(fromApp, (_e, ext, choice) => {
  ext = String(ext || '').toLowerCase().replace(/^\./, '');
  if (!/^[a-z0-9_+-]{1,12}$/.test(ext)) throw new Error('not a file type');
  if (choice && ['osada', 'program', 'system', 'ask'].includes(choice.how)) {
    const e = choice.how === 'program' ? apps.byId(choice.app) : null;
    config.open.types[ext] = { how: choice.how, app: e ? e.id : '', appName: e ? e.name : '' };
  } else delete config.open.types[ext];
  cfg.save();
}));
ipcMain.handle('set:forget', guard(fromApp, (_e, key) => { delete config.open.files[String(key)]; cfg.save(); }));
ipcMain.handle('set:files', guard(fromApp, (_e, on) => filesOn(!!on)));
ipcMain.handle('set:autostart', guard(fromApp, (_e, on) => autostart(!!on)));
ipcMain.handle('set:server', guard(fromApp, (_e, url) => setServer(url)));
ipcMain.handle('set:unpair', guard(fromApp, () => { config.pw = ''; config.user = ''; pairChecked = false; cfg.save(); }));

/* Round 57: synced folders (osada-sync) */
ipcMain.handle('set:sync', guard(fromApp, async () => Object.assign(await sync.status(), { osada: config.server, osadaUser: config.user })));
ipcMain.handle('set:syncSetup', guard(fromApp, async () => {
  const r = await davPassword(`osada-sync on ${os.hostname()}`);
  return sync.setup(config.server, r.user, r.password);
}));
ipcMain.handle('set:syncPick', guard(fromApp, async () => {
  const r = await dialog.showOpenDialog(settingsWin || undefined, { title: 'a folder to keep in sync', properties: ['openDirectory', 'createDirectory'] });
  return r.canceled ? '' : r.filePaths[0];
}));
ipcMain.handle('set:syncAdd', guard(fromApp, (_e, local, remote) => sync.add(String(local || ''), String(remote || ''))));
ipcMain.handle('set:syncRemove', guard(fromApp, (_e, local) => sync.remove(String(local || ''))));
ipcMain.handle('set:syncOnce', guard(fromApp, () => sync.once()));
ipcMain.handle('set:syncService', guard(fromApp, (_e, on) => sync.setService(!!on)));

ipcMain.handle('start:config', guard(fromApp, () => ({ server: config.server, recent: (config.recent || []).filter(p => fs.existsSync(p)) })));
ipcMain.handle('start:server', guard(fromApp, (_e, url) => {
  const r = setServer(url);
  if (r.ok && startWin) startWin.close();
  return r;
}));
ipcMain.handle('start:pick', guard(fromApp, () => pickFile(startWin)));
ipcMain.handle('start:open', guard(fromApp, (_e, p) => { if ((config.recent || []).includes(p)) officeWindow(p); }));

function setServer(url) {
  let u;
  try { u = new URL(/^https?:\/\//.test(url) ? url : 'https://' + url); } catch (e) { return { error: 'that is no address' }; }
  if (!/^https?:$/.test(u.protocol)) return { error: 'an https:// address' };
  if (u.origin !== config.server) {
    config.server = u.origin;
    config.pw = '';
    config.user = '';
    pairChecked = false;
    cfg.save();
    if (serverWin && !serverWin.isDestroyed()) serverWin.close();
  }
  serverWindow();
  return { ok: true };
}

/* ---- osada in GNOME Files; the session's autostart ---- */
async function filesOn(on) {
  if (on) {
    const pw = cfg.unseal(config.pw);
    if (!pw) throw new Error('sign in to osada in this app first');
    const err = await filesmount.mount(pw);
    if (err) throw new Error(err);
    filesmount.bookmark(true);
  } else {
    await filesmount.unmount();
    try { filesmount.bookmark(false); } catch (e) { /* no bookmarks */ }
  }
  config.files = on;
  cfg.save();
  return { uri: filesmount.uri() };
}

function autostart(on) {
  const f = path.join(process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config'), 'autostart', 'osada-desktop.desktop');
  if (on) {
    const exe = apps.which('osada-desktop') || process.execPath;
    fs.mkdirSync(path.dirname(f), { recursive: true });
    fs.writeFileSync(f, `[Desktop Entry]\nType=Application\nName=osada desktop\nComment=osada in Files, and saves of open files that are not up yet\nExec=${exe} --background\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n`);
  } else {
    try { fs.unlinkSync(f); } catch (e) { /* not there */ }
  }
  config.autostart = on;
  cfg.save();
}

/* Round 42: which versions: this app's, osada's (the server's), Electron's, LibreOffice's files */
async function about(parent) {
  let server = config.server ? new URL(config.server).host : 'none set';
  if (config.server && cfg.unseal(config.pw)) {
    try { const m = await remote.me(); server += ` — osada ${m.version || '?'}, signed in as ${m.user}`; } catch (e) { server += ' — not reached'; }
  } else if (config.server) server += ' — not paired yet (sign in)';
  const eng = (config.engine && config.engine['soffice.wasm'] && config.engine['soffice.wasm'].sha) || '';
  question(parent, {
    type: 'info', buttons: ['OK'], title: 'about osada desktop', message: `osada desktop ${VERSION}`,
    detail: `osada: ${server}\nLibreOffice's files in the app: ${eng ? eng.slice(0, 16) : 'not checked yet'}\nElectron ${process.versions.electron}, Chromium ${process.versions.chrome}`,
  });
}

function menu() {
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    { label: 'osada', submenu: [
      // Round 42: the version at the very top
      { label: `osada desktop ${VERSION}`, click: () => about(BrowserWindow.getFocusedWindow()) },
      { type: 'separator' },
      { label: 'osada (the server)', click: () => serverWindow() },
      { label: 'files open on this computer', click: () => filesWindow() },
      { label: 'settings: where files open, Files, synced folders, autostart', click: () => settingsWindow() },
      { type: 'separator' },
      { label: 'open a file on this computer in the office…', accelerator: 'CmdOrCtrl+O', click: () => pickFile(BrowserWindow.getFocusedWindow()) },
      { label: 'the start page: server, recent files', click: () => startWindow() },
      { type: 'separator' },
      { role: 'quit' },
    ] },
    { label: 'edit', submenu: [{ role: 'undo' }, { role: 'redo' }, { type: 'separator' }, { role: 'cut' }, { role: 'copy' }, { role: 'paste' }, { role: 'selectAll' }] },
    { label: 'view', submenu: [{ role: 'reload' }, { role: 'zoomIn' }, { role: 'zoomOut' }, { role: 'resetZoom' }, { role: 'togglefullscreen' }, { type: 'separator' }, { role: 'toggleDevTools' }] },
    { label: 'help', submenu: [{ label: `about osada desktop ${VERSION}`, click: () => about(BrowserWindow.getFocusedWindow()) }] },
  ]));
}

/* the files named on the command line (--office optional), the rest is Chromium's */
function filesIn(argv) {
  return argv.slice(app.isPackaged ? 1 : 2).filter(a => !a.startsWith('-') && fs.existsSync(a) && fs.statSync(a).isFile());
}

let quitting = false;
if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', (_e, argv, cwd) => {
    if (argv.includes('--background')) return;
    const fl = filesIn(argv).map(f => path.resolve(cwd, f));
    if (fl.length) fl.forEach(officeWindow);
    else { serverWindow(); if (opened.count()) filesWindow(); }
  });
  /* Round 46: right click on a field or on selected text: cut, copy, paste, select all (osada's
   lists have their own menu: desk:menu) */
app.on('web-contents-created', (_e, wc) => {
  wc.on('context-menu', (_ev, p) => {
    const ef = p.editFlags || {};
    const tpl = p.isEditable
      ? [{ role: 'cut', enabled: !!ef.canCut }, { role: 'copy', enabled: !!ef.canCopy }, { role: 'paste', enabled: !!ef.canPaste }, { type: 'separator' }, { role: 'selectAll' }]
      : p.selectionText && p.selectionText.trim() ? [{ role: 'copy' }] : [];
    if (tpl.length) Menu.buildFromTemplate(tpl).popup({ window: BrowserWindow.fromWebContents(wc) || undefined });
  });
});

app.whenReady().then(async () => {
    cfg.load();
    protocol.handle(SCHEME, serve);
    protocol.handle(engine.SCHEME, engine.serve);
    menu();
    opened.start({
      changed: list => { for (const w of [filesWin]) if (w && !w.isDestroyed()) w.webContents.send('of:changed', list); },
      notify,
    });
    await opened.recover().catch(e => console.error('osada desktop: recovering', e));
    if (config.files && cfg.unseal(config.pw)) filesOn(true).catch(e => notify(`osada in Files: ${e.message}`));
    if (process.argv.includes('--background')) {
      if (opened.count()) filesWindow();
      else setTimeout(() => { if (!BrowserWindow.getAllWindows().length && !opened.count()) app.quit(); }, 20000);
      return;
    }
    const fl = filesIn(process.argv);
    if (fl.length) fl.forEach(officeWindow);
    else { serverWindow(); if (opened.count()) filesWindow(); }
  });
  app.on('window-all-closed', () => {
    if (opened.count()) notify(`osada desktop keeps running: ${opened.count()} file(s) open in programs. Start it again to see them.`);
    else app.quit();
  });
  app.on('before-quit', e => {
    if (quitting || !opened.count()) return;
    e.preventDefault();
    question(null, {
      type: 'question', message: 'Files are still open in programs',
      detail: 'osada desktop keeps them locked on osada and saves them up while it runs.',
      buttons: ['Keep it running', 'Finish them and quit', 'Quit anyway (their locks end within 10 minutes)'], defaultId: 0, cancelId: 0,
    }).then(async r => {
      if (r.response === 0) return;
      if (r.response === 1) await opened.finishAll();
      quitting = true;
      app.quit();
    });
  });
}
