/* osada desktop (Round 40): the programs on this computer, as the desktop knows them. A file's type
   (MIME) from shared-mime-info's globs2, the programs for a type from the .desktop files (the XDG
   data folders, Flatpak's exports too), the system's choice from xdg-mime; a program started with
   its Exec line, a file given to it as the line says (%f %F %u %U). */
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const cp = require('child_process');

const home = os.homedir();

function dataDirs() {
  const own = process.env.XDG_DATA_HOME || path.join(home, '.local/share');
  const sys = (process.env.XDG_DATA_DIRS || '/usr/local/share:/usr/share').split(':').filter(Boolean);
  return [...new Set([own, path.join(home, '.local/share/flatpak/exports/share'), '/var/lib/flatpak/exports/share', ...sys])];
}

// when the system has no MIME database
const FALLBACK = {
  odt: 'application/vnd.oasis.opendocument.text', ott: 'application/vnd.oasis.opendocument.text-template',
  ods: 'application/vnd.oasis.opendocument.spreadsheet', odp: 'application/vnd.oasis.opendocument.presentation',
  odg: 'application/vnd.oasis.opendocument.graphics',
  docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document', doc: 'application/msword',
  xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', xls: 'application/vnd.ms-excel',
  pptx: 'application/vnd.openxmlformats-officedocument.presentationml.presentation', ppt: 'application/vnd.ms-powerpoint',
  rtf: 'application/rtf', csv: 'text/csv', txt: 'text/plain', md: 'text/markdown', pdf: 'application/pdf',
  png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', svg: 'image/svg+xml',
};

let globs = null;
function loadGlobs() {
  globs = new Map();
  for (const d of dataDirs()) {
    let t;
    try { t = fs.readFileSync(path.join(d, 'mime/globs2'), 'utf8'); } catch (e) { continue; }
    for (const l of t.split('\n')) {
      if (!l || l[0] === '#') continue;
      const [w, mime, glob] = l.split(':');
      const m = /^\*\.([^*?[\]]+)$/.exec(glob || '');
      if (!m) continue;
      const ext = m[1].toLowerCase(), prev = globs.get(ext);
      if (!prev || +w > prev.w) globs.set(ext, { w: +w, mime });
    }
  }
}

function extOf(name) { const m = /\.([^./]+)$/.exec(name || ''); return m ? m[1].toLowerCase() : ''; }

function mimeOf(name) {
  if (!globs) loadGlobs();
  const ext = extOf(name);
  return (globs.get(ext) || {}).mime || FALLBACK[ext] || 'application/octet-stream';
}

function which(cmd) {
  if (!cmd) return null;
  if (cmd.includes('/')) return fs.existsSync(cmd) ? cmd : null;
  for (const d of (process.env.PATH || '/usr/bin:/bin').split(':')) {
    const p = path.join(d, cmd);
    try { fs.accessSync(p, fs.constants.X_OK); return p; } catch (e) { /* not here */ }
  }
  return null;
}

function parseEntry(file) {
  let t;
  try { t = fs.readFileSync(file, 'utf8'); } catch (e) { return null; }
  const e = {};
  let main = false;
  const lang = (process.env.LC_ALL || process.env.LC_MESSAGES || process.env.LANG || '').split('.')[0];
  for (const raw of t.split('\n')) {
    const l = raw.trim();
    if (!l || l[0] === '#') continue;
    if (l[0] === '[') { main = l === '[Desktop Entry]'; continue; }
    if (!main) continue;
    const i = l.indexOf('=');
    if (i < 0) continue;
    const k = l.slice(0, i).trim(), v = l.slice(i + 1).trim();
    if (['Name', 'Exec', 'MimeType', 'NoDisplay', 'Hidden', 'Type', 'TryExec'].includes(k)) e[k] = v;
    else if (lang && (k === `Name[${lang}]` || k === `Name[${lang.split('_')[0]}]`)) e.LName = e.LName || v;
  }
  if (e.Type !== 'Application' || !e.Exec || e.Hidden === 'true') return null;
  if (e.TryExec && !which(e.TryExec)) return null;
  return { id: path.basename(file), file, name: e.LName || e.Name || path.basename(file, '.desktop'), exec: e.Exec,
    mimes: (e.MimeType || '').split(';').filter(Boolean), hidden: e.NoDisplay === 'true' };
}

let entries = null;
function all() {
  if (entries) return entries;
  entries = new Map();
  for (const d of dataDirs()) {
    let names;
    try { names = fs.readdirSync(path.join(d, 'applications')); } catch (e) { continue; }
    for (const n of names) {
      // the first folder that has an id wins (XDG)
      if (!n.endsWith('.desktop') || entries.has(n)) continue;
      const e = parseEntry(path.join(d, 'applications', n));
      if (e) entries.set(n, e); else entries.set(n, null);
    }
  }
  for (const [k, v] of entries) if (!v) entries.delete(k);
  return entries;
}
function reload() { entries = null; globs = null; }

/* the system's program for a type (xdg-mime), or null */
function defaultFor(mime) {
  try {
    const id = cp.execFileSync('xdg-mime', ['query', 'default', mime], { timeout: 4000, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    return (id && all().get(id)) || null;
  } catch (e) { return null; }
}

/* the programs that say they open a type (the system's first), osada desktop itself left out */
function forType(mime) {
  const def = defaultFor(mime);
  const list = [...all().values()].filter(e => e.mimes.includes(mime) && !/^osada/.test(e.id));
  list.sort((a, b) => (b === def) - (a === def) || a.name.localeCompare(b.name));
  return { def: def ? { id: def.id, name: def.name } : null, apps: list.map(e => ({ id: e.id, name: e.name })) };
}

function byId(id) { return all().get(id) || null; }

/* an Exec line's words (the spec's quoting) */
function words(exec) {
  const out = [];
  let cur = '', q = false, any = false;
  for (let i = 0; i < exec.length; i++) {
    const c = exec[i];
    if (q) {
      if (c === '\\' && i + 1 < exec.length) { cur += exec[++i]; continue; }
      if (c === '"') { q = false; continue; }
      cur += c;
    } else if (c === '"') { q = true; any = true; }
    else if (c === ' ' || c === '\t') { if (cur || any) out.push(cur); cur = ''; any = false; }
    else cur += c;
  }
  if (cur || any) out.push(cur);
  return out;
}

/* the command a program's Exec line makes for a file */
function command(entry, file) {
  const out = [];
  let given = false;
  for (const w of words(entry.exec)) {
    if (/^%[fFuU]$/.test(w)) { out.push(file); given = true; continue; }
    if (w === '%i' || w === '%c' || w === '%k') { if (w === '%c') out.push(entry.name); else if (w === '%k') out.push(entry.file); continue; }
    if (/^%[a-zA-Z]$/.test(w)) continue;
    out.push(w.replace(/%([%fFuU])/g, (m, c) => { if (c === '%') return '%'; given = true; return file; }));
  }
  if (!given) out.push(file);
  return out;
}

/* starts a program with the file: its process (to see it end); env: more for it (Round 46) */
function launch(entry, file, env) {
  const [cmd, ...args] = command(entry, file);
  const child = cp.spawn(cmd, args, { detached: true, stdio: 'ignore', cwd: path.dirname(file), ...(env ? { env: { ...process.env, ...env } } : {}) });
  child.on('error', () => { /* told by the caller through exit */ });
  child.unref();
  return child;
}

module.exports = { mimeOf, extOf, forType, defaultFor, byId, launch, command, words, reload, which };
