/* osada desktop (Round 28): osada in a window of its own, and its office (LibreOffice in
   WebAssembly, with Basic and VBA) for files on this computer too.

     osada-desktop                 your osada (the server set on the start page), else the start page
     osada-desktop FILE...         each file in the office (also --office FILE...)

   The server's pages come from the server as in a browser (its sign-in, its cookies kept here).
   The app's own pages are osada-app://app/ (the start page) and osada-app://office/ (the office
   page and LibreOffice's files, bundled), served with the headers LibreOffice's threads need. An
   office window reads and writes only the file it was opened with (a token, not a path). */
'use strict';

const { app, BrowserWindow, Menu, dialog, ipcMain, protocol, shell } = require('electron');
const fs = require('fs');
const fsp = fs.promises;
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { Readable } = require('stream');

const SCHEME = 'osada-app';
// LibreOffice draws with WebGL: where the GPU is not allowed (a VM, a remote desktop, no driver),
// Chromium's software WebGL instead of none (none stops LibreOffice's threads)
app.commandLine.appendSwitch('enable-unsafe-swiftshader');
protocol.registerSchemesAsPrivileged([{ scheme: SCHEME, privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true, stream: true } }]);

const HERE = __dirname;
const ROOTS = { app: path.join(HERE, 'ui'), office: path.join(HERE, 'office') };
const OFFICE_TYPES = ['odt', 'ott', 'ods', 'ots', 'odp', 'otp', 'odg', 'otg', 'docx', 'docm', 'dotx', 'doc', 'dot', 'rtf', 'xlsx', 'xlsm', 'xltx', 'xls', 'xlt', 'pptx', 'pptm', 'potx', 'ppt', 'pps', 'csv', 'txt'];

/* ---- settings: the server, the files opened lately ---- */
const CONFIG = () => path.join(app.getPath('userData'), 'config.json');
let config = { server: '', recent: [] };
function loadConfig() {
  try { config = Object.assign(config, JSON.parse(fs.readFileSync(CONFIG(), 'utf8'))); } catch (e) { /* first start */ }
}
function saveConfig() {
  fs.mkdirSync(path.dirname(CONFIG()), { recursive: true });
  fs.writeFileSync(CONFIG(), JSON.stringify(config, null, 1));
}
function remember(p) {
  config.recent = [p].concat((config.recent || []).filter(x => x !== p)).slice(0, 12);
  saveConfig();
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

/* ---- files on this computer, for the office windows: a token each ---- */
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
ipcMain.handle('local:read', async (_e, t) => {
  const f = fileOf(t);
  const [bytes, st] = await Promise.all([fsp.readFile(f), fsp.stat(f)]);
  return { bytes: new Uint8Array(bytes), etag: etagOf(st) };
});
ipcMain.handle('local:stat', async (_e, t) => ({ etag: etagOf(await fsp.stat(fileOf(t))) }));
ipcMain.handle('local:write', async (_e, t, bytes, ifMatch) => {
  const f = fileOf(t);
  if (ifMatch && ifMatch !== '*') {
    let now = null;
    try { now = etagOf(await fsp.stat(f)); } catch (e) { now = null; }
    if (now !== ifMatch) return { status: 412, ok: false, error: 'changed on disk meanwhile' };
  }
  try {
    await writeAtomic(f, bytes);
    return { status: 200, ok: true, data: { etag: etagOf(await fsp.stat(f)) } };
  } catch (e) { return { status: 500, ok: false, error: e.message }; }
});
ipcMain.handle('local:writeNext', async (_e, t, name, bytes, overwrite) => {
  const f = fileOf(t);
  const base = path.basename(String(name || ''));
  if (!base || base.startsWith('.')) return { status: 400, ok: false, error: 'no such name' };
  const to = path.join(path.dirname(f), base);
  if (!overwrite && fs.existsSync(to)) return { status: 409, ok: false, error: `${base} is there already` };
  try { await writeAtomic(to, bytes); return { status: 201, ok: true, data: {} }; } catch (e) { return { status: 500, ok: false, error: e.message }; }
});
ipcMain.handle('local:user', async () => {
  let name = os.userInfo().username;
  try {
    const line = fs.readFileSync('/etc/passwd', 'utf8').split('\n').find(l => l.startsWith(name + ':'));
    const gecos = line && line.split(':')[4].split(',')[0];
    if (gecos) name = gecos;
  } catch (e) { /* the login name then */ }
  return { username: name, upn: '' };
});

/* ---- windows ---- */
function officeWindow(file) {
  const abs = path.resolve(file);
  if (!fs.existsSync(abs)) { dialog.showErrorBox('osada', `${abs}: no such file`); return; }
  remember(abs);
  const w = new BrowserWindow({
    width: 1400, height: 900, title: path.basename(abs) + ' · office',
    webPreferences: { preload: path.join(HERE, 'preload-office.js'), contextIsolation: true, sandbox: true },
  });
  // LibreOffice has its menus: none of the app's, so that its keys (ctrl+c, ctrl+s, …) reach it
  w.setMenu(null);
  const q = new URLSearchParams({ local: tokenFor(abs), path: '/' + path.basename(abs) });
  // OSADA_DESKTOP_TEST=1: the office page's test hook (desktop/test_desktop.js)
  w.loadURL(`${SCHEME}://office/index.html?${q}${process.env.OSADA_DESKTOP_TEST === '1' ? '#test' : ''}`);
  w.webContents.setWindowOpenHandler(({ url }) => {
    // the PDF made for printing
    if (url.startsWith('blob:')) return { action: 'allow' };
    if (/^https?:/.test(url)) shell.openExternal(url);
    return { action: 'deny' };
  });
  return w;
}
let serverWin = null, startWin = null;
function serverWindow() {
  if (!config.server) return startWindow();
  if (serverWin && !serverWin.isDestroyed()) { serverWin.focus(); return serverWin; }
  const origin = new URL(config.server).origin;
  serverWin = new BrowserWindow({ width: 1400, height: 920, title: 'osada', webPreferences: { contextIsolation: true, sandbox: true } });
  serverWin.loadURL(origin + '/files/home/');
  const inside = url => { try { return new URL(url).origin === origin; } catch (e) { return false; } };
  serverWin.webContents.on('will-navigate', (e, url) => { if (!inside(url)) { e.preventDefault(); shell.openExternal(url); } });
  serverWin.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('blob:') || inside(url)) return { action: 'allow', overrideBrowserWindowOptions: { width: 1300, height: 900 } };
    if (/^(https?|mailto):/.test(url)) shell.openExternal(url);
    return { action: 'deny' };
  });
  serverWin.on('closed', () => { serverWin = null; });
  return serverWin;
}
function startWindow() {
  if (startWin && !startWin.isDestroyed()) { startWin.focus(); return startWin; }
  startWin = new BrowserWindow({ width: 760, height: 640, title: 'osada', webPreferences: { preload: path.join(HERE, 'preload-start.js'), contextIsolation: true, sandbox: true } });
  startWin.setMenu(null);
  startWin.loadURL(`${SCHEME}://app/start.html`);
  startWin.on('closed', () => { startWin = null; });
  return startWin;
}
async function pickFile(parent) {
  const r = await dialog.showOpenDialog(parent || undefined, {
    title: 'open in the office', properties: ['openFile', 'multiSelections'],
    filters: [{ name: 'documents, spreadsheets, presentations', extensions: OFFICE_TYPES }, { name: 'all files', extensions: ['*'] }],
  });
  if (!r.canceled) r.filePaths.forEach(officeWindow);
}
ipcMain.handle('start:config', () => ({ server: config.server, recent: (config.recent || []).filter(p => fs.existsSync(p)) }));
ipcMain.handle('start:server', (_e, url) => {
  let u;
  try { u = new URL(/^https?:\/\//.test(url) ? url : 'https://' + url); } catch (e) { return { error: 'that is no address' }; }
  if (!/^https?:$/.test(u.protocol)) return { error: 'an https:// address' };
  config.server = u.origin;
  saveConfig();
  serverWindow();
  if (startWin) startWin.close();
  return { ok: true };
});
ipcMain.handle('start:pick', () => pickFile(startWin));
ipcMain.handle('start:open', (_e, p) => { if ((config.recent || []).includes(p)) officeWindow(p); });

function menu() {
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    { label: 'osada', submenu: [
      { label: 'open a file on this computer…', accelerator: 'CmdOrCtrl+O', click: () => pickFile(BrowserWindow.getFocusedWindow()) },
      { label: 'osada (the server)', click: () => serverWindow() },
      { label: 'the start page: server, recent files', click: () => startWindow() },
      { type: 'separator' },
      { role: 'quit' },
    ] },
    { label: 'edit', submenu: [{ role: 'undo' }, { role: 'redo' }, { type: 'separator' }, { role: 'cut' }, { role: 'copy' }, { role: 'paste' }, { role: 'selectAll' }] },
    { label: 'view', submenu: [{ role: 'reload' }, { role: 'zoomIn' }, { role: 'zoomOut' }, { role: 'resetZoom' }, { role: 'togglefullscreen' }, { type: 'separator' }, { role: 'toggleDevTools' }] },
  ]));
}

/* the files named on the command line (--office optional), the rest is Chromium's */
function filesIn(argv) {
  return argv.slice(app.isPackaged ? 1 : 2).filter(a => !a.startsWith('-') && fs.existsSync(a) && fs.statSync(a).isFile());
}

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', (_e, argv, cwd) => {
    const fl = filesIn(argv).map(f => path.resolve(cwd, f));
    if (fl.length) fl.forEach(officeWindow); else serverWindow();
  });
  app.whenReady().then(() => {
    loadConfig();
    protocol.handle(SCHEME, serve);
    menu();
    const fl = filesIn(process.argv);
    if (fl.length) fl.forEach(officeWindow); else serverWindow();
  });
  app.on('window-all-closed', () => app.quit());
}
