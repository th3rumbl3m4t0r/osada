/* osada desktop (Round 40): osada's files open in programs on this computer.

   A file opened to edit is locked on osada (WebDAV LOCK, refreshed every few minutes), put into a
   folder of its own here (~/.local/share/osada-desktop/open/<id>/<its name>) and given to the
   program. Each save the program makes there goes up at once (PUT with the lock's token and the
   version it was made from). When the program is done with it, the last save goes up, the lock
   ends and the copy here goes (kept a week in …/closed/, just in case).

   When is a program done? What is seen of it: LibreOffice's lock file next to it (.~lock.<name>#),
   a process of this person with the file open or named on its command line, the program osada
   started still running. Seen once, then gone for ten seconds: done. A program never seen with it
   (one that reads the file and lets go, and was running already) cannot be told: the file stays
   open in osada's list until "done" is pressed there.

   A save that cannot go up as the file (the lock was lost to someone else, or the file changed on
   osada meanwhile) goes up next to it as "<name> (<user>'s copy …)", so nothing is lost; the network
   gone, it is kept and tried again. Read-only copies are only cleaned up. */
'use strict';
const fs = require('fs');
const fsp = fs.promises;
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { app, shell } = require('electron');
const apps = require('./apps');
const artcraft = require('./artcraft');
const remote = require('./remote');
const { config } = require('./config');

const ROOT = () => path.join(process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local/share'), 'osada-desktop');
const STATE = () => path.join(app.getPath('userData'), 'open.json');
const POLL_MS = 5000;
const REFRESH_MS = 4 * 60000;
const LOCK_SECS = 600;
const SEEN_WAIT_MS = 90000;
const GONE_POLLS = 2;
const KEEP_DAYS = 7;
const RUNTIME = ['watcher', 'timer', 'child', 'childEnd', 'childQuick', 'gone', 'busy', 'again', 'launched'];

const list = new Map();
let hooks = { changed() {}, notify() {} };
let ticking = null;

const now = () => Date.now();
const sha = b => crypto.createHash('sha256').update(b).digest('hex');
const idOf = (server, loc, p) => sha(`${server}\n${loc}\n${p}`).slice(0, 16);

function persist() {
  const out = [...list.values()].map(e => Object.fromEntries(Object.entries(e).filter(([k]) => !RUNTIME.includes(k))));
  try {
    fs.mkdirSync(path.dirname(STATE()), { recursive: true, mode: 0o700 });
    fs.writeFileSync(STATE() + '.tmp', JSON.stringify(out, null, 1), { mode: 0o600 });
    fs.renameSync(STATE() + '.tmp', STATE());
  } catch (e) { console.error('osada desktop: open.json', e.message); }
}

function changed() { persist(); hooks.changed(snapshot()); }

function snapshot() {
  return [...list.values()].map(e => ({
    id: e.id, name: e.name, loc: e.loc, path: e.path, mode: e.mode, how: e.how, appName: e.appName, opened: e.opened,
    savedAt: e.savedAt || 0, pending: !!e.pending, lost: !!e.lost, unknown: !!e.unknown, seen: !!e.seen, error: e.error || '',
    copyName: e.copyName || '', local: e.local,
  }));
}

function find(server, loc, p) { return list.get(idOf(server, loc, p)) || null; }

/* ---- starting ---- */

async function begin(o) {
  const id = idOf(config.server, o.loc, o.path);
  const dir = path.join(ROOT(), o.mode === 'read' ? 'read-only' : 'open', id);
  await fsp.mkdir(dir, { recursive: true, mode: 0o700 });
  const local = path.join(dir, o.name);
  try { await fsp.chmod(local, 0o600); } catch (e) { /* new */ }
  await fsp.writeFile(local, o.bytes, { mode: o.mode === 'read' ? 0o444 : 0o644 });
  if (o.mode === 'read') await fsp.chmod(local, 0o444);
  const st = await fsp.stat(local);
  const e = {
    id, server: config.server, user: config.user, loc: o.loc, path: o.path, name: o.name, href: o.href, mode: o.mode,
    how: o.how, appId: o.appId || '', appName: o.appName || '', token: o.token || '', etag: o.etag || '', sha: sha(o.bytes),
    local, mtime: st.mtimeMs, size: st.size, opened: now(), lockAt: now(), seen: false, unknown: false, lost: false, pending: false,
  };
  list.set(id, e);
  watch(e);
  await launch(e);
  changed();
  return e;
}

async function launch(e) {
  e.launched = now();
  e.childEnd = 0;
  e.child = null;
  // Round 46: the system's program for it is ArtCraft's WordCraft, to edit: started here (as the
  // system would) with its control channel, for its AutoSave
  let entry = e.how === 'program' && e.appId ? apps.byId(e.appId) : null;
  if (e.how === 'system' && e.mode === 'edit') {
    const def = apps.defaultFor(apps.mimeOf(e.name));
    if (def && artcraft.craftOf(def)) entry = def;
  }
  if (entry) {
    const ctl = e.mode === 'edit' ? await artcraft.prepare(entry).catch(() => null) : null;
    const child = apps.launch(entry, e.local, ctl ? ctl.env : null);
    e.child = child;
    child.on('exit', () => { e.childEnd = now(); e.childQuick = now() - e.launched < 4000; });
    child.on('error', err => { e.childEnd = now(); e.childQuick = true; hooks.notify(`${e.appName}: ${err.message}`); });
    if (ctl) autosaveIn(ctl, e);
    return;
  }
  if (e.how === 'program' && e.appId) hooks.notify(`${e.appName || e.appId} is no longer on this computer: opened as the system does`);
  const err = await shell.openPath(e.local);
  if (err) hooks.notify(`${e.name}: ${err}`);
}

/* Round 46: AutoSave on in WordCraft for the file (lib/artcraft.js); its channel off there: said
   once a run, with where to turn it on */
let craftSaid = false;
function autosaveIn(ctl, e) {
  artcraft.autosave(ctl, e.local).then(
    doc => console.log(`osada desktop: ${ctl.name}: AutoSave on for ${e.name}${doc !== null ? ` (its document ${doc})` : ''}`),
    err => {
      console.log(`osada desktop: ${err.message}`);
      if (!craftSaid && !e.childEnd) { craftSaid = true; hooks.notify(`${e.name}: AutoSave in ${ctl.name} could not be turned on (${err.message}); save there as usual: each save goes up to osada.`); }
    });
}

/* ---- saves going up ---- */

function watch(e) {
  try {
    e.watcher = fs.watch(path.dirname(e.local), (ev, f) => { if (!f || f === e.name) schedule(e); });
    e.watcher.on('error', () => {});
  } catch (err) { /* polled anyway */ }
}

function schedule(e, ms = 1500) {
  clearTimeout(e.timer);
  e.timer = setTimeout(() => check(e).catch(() => {}), ms);
}

async function check(e) {
  if (e.mode === 'read' || !list.has(e.id)) return;
  if (e.busy) { e.again = true; return e.busy; }
  e.busy = (async () => {
    let st;
    try { st = await fsp.stat(e.local); } catch (err) { return; /* being replaced: its rename comes */ }
    if (!e.pending && st.mtimeMs === e.mtime && st.size === e.size) return;
    const bytes = await fsp.readFile(e.local);
    e.mtime = st.mtimeMs;
    e.size = st.size;
    const h = sha(bytes);
    if (h === e.sha && !e.pending) return;
    await upload(e, bytes, h);
  })();
  try { await e.busy; } finally {
    e.busy = null;
    if (e.again) { e.again = false; schedule(e, 300); }
  }
}

function stamp() {
  const d = new Date(), p = n => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}.${p(d.getMinutes())}`;
}

async function upload(e, bytes, h) {
  try {
    if (e.copyHref) {
      const r = await remote.put(e.copyHref, bytes, {});
      if (!r.ok) throw new remote.HttpError(r.status);
    } else {
      const r = await remote.put(e.href, bytes, { token: e.token, etag: e.etag });
      if (r.status === 412 || r.status === 423) {
        await toCopy(e, bytes, r.status === 412 ? 'it changed in osada meanwhile' : 'someone else has it now');
      } else if (!r.ok) {
        throw new remote.HttpError(r.status);
      } else {
        e.etag = r.etag || e.etag;
      }
    }
    e.sha = h;
    e.savedAt = now();
    e.pending = false;
    e.error = '';
  } catch (err) {
    e.pending = true;
    e.error = err.status ? `osada answered ${err.status}` : `not saved to osada yet (${err.message}); trying again`;
  }
  changed();
}

/* saves from now on go next to the file, as a copy */
async function toCopy(e, bytes, why) {
  const dot = e.name.lastIndexOf('.');
  const stem = dot > 0 ? e.name.slice(0, dot) : e.name, ext = dot > 0 ? e.name.slice(dot) : '';
  const dir = e.path.split('/').filter(Boolean).slice(0, -1).join('/');
  for (let k = 1; k < 20; k++) {
    const name = `${stem} (${e.user}'s copy, ${stamp()}${k > 1 ? ' ' + k : ''})${ext}`;
    const h = remote.href(e.loc, (dir ? dir + '/' : '') + name);
    const r = await remote.put(h, bytes, { create: true });
    if (r.status === 412) continue;
    if (!r.ok) throw new remote.HttpError(r.status);
    e.copyHref = h;
    e.copyName = name;
    e.lost = true;
    hooks.notify(`${e.name}: ${why}. Your changes are saved next to it as ${name}.`);
    return;
  }
  throw new Error('no free name for a copy');
}

/* ---- the lock ---- */

async function keepLock(e) {
  if (e.mode !== 'edit' || e.lost || !e.token || now() - e.lockAt < REFRESH_MS) return;
  try {
    if (!(await remote.refresh(e.href, e.token, LOCK_SECS))) {
      const r = await remote.lock(e.href, e.appName, LOCK_SECS);
      if (r.held) {
        e.lost = true;
        e.token = '';
        hooks.notify(`${e.name}: osada lost this computer's lock and someone else has the file now; your saves go next to it as a copy.`);
      } else {
        e.token = r.token;
      }
    }
    e.lockAt = now();
    changed();
  } catch (err) { /* the network: next time */ }
}

/* ---- when the program is done ---- */

function lockFile(e) { return path.join(path.dirname(e.local), `.~lock.${e.name}#`); }

/* the files a process of this person has open or names on its command line */
function scan(paths) {
  const found = new Set();
  if (!paths.size) return found;
  const uid = process.getuid();
  let pids;
  try { pids = fs.readdirSync('/proc').filter(n => /^\d+$/.test(n)); } catch (err) { return found; }
  for (const pid of pids) {
    if (+pid === process.pid) continue;
    const base = '/proc/' + pid;
    try { if (fs.statSync(base).uid !== uid) continue; } catch (err) { continue; }
    try {
      for (const a of fs.readFileSync(base + '/cmdline', 'utf8').split('\0')) {
        const p = a.startsWith('file://') ? decodeURIComponent(a.slice(7)) : a;
        if (paths.has(p)) found.add(p);
      }
    } catch (err) { /* gone */ }
    let fds;
    try { fds = fs.readdirSync(base + '/fd'); } catch (err) { continue; }
    for (const fd of fds) {
      try { const t = fs.readlinkSync(base + '/fd/' + fd); if (paths.has(t)) found.add(t); } catch (err) { /* gone */ }
    }
  }
  return found;
}

async function tick() {
  if (!list.size) return;
  const busy = scan(new Set([...list.values()].map(e => e.local)));
  for (const e of [...list.values()]) {
    await keepLock(e);
    if (e.mode === 'edit') {
      if (e.pending) await check(e).catch(() => {});
      else {
        try { const st = fs.statSync(e.local); if (st.mtimeMs !== e.mtime || st.size !== e.size) schedule(e, 200); } catch (err) { /* being replaced */ }
      }
    }
    const child = e.child && !e.childEnd && !e.childQuick;
    const used = busy.has(e.local) || fs.existsSync(lockFile(e)) || child;
    if (used) {
      if (!e.seen || e.unknown) { e.seen = true; e.unknown = false; changed(); }
      e.gone = 0;
    } else if (e.seen) {
      e.gone = (e.gone || 0) + 1;
      if (e.gone >= GONE_POLLS) await finish(e, 'closed').catch(err => console.error('osada desktop: finishing', err));
    } else if (!e.unknown && now() - e.opened > SEEN_WAIT_MS) {
      e.unknown = true;
      changed();
      hooks.notify(`osada cannot tell when ${e.appName || 'the program'} is done with ${e.name}: press "done" in osada's open files when you have closed it.`);
    }
  }
}

/* the file is done with: the last save up, the lock ended, the copy here put away */
async function finish(e, why) {
  if (!list.has(e.id)) return true;
  if (e.mode === 'edit') {
    await check(e).catch(() => {});
    if (e.busy) await e.busy.catch(() => {});
    if (e.pending) {
      hooks.notify(`${e.name}: not saved to osada yet; osada desktop keeps it and tries again.`);
      return false;
    }
    if (e.token && !e.lost) await remote.unlock(e.href, e.token).catch(() => {});
  }
  clearTimeout(e.timer);
  try { e.watcher && e.watcher.close(); } catch (err) { /* closed */ }
  const dir = path.dirname(e.local);
  try {
    if (e.mode === 'edit') {
      const keep = path.join(ROOT(), 'closed', new Date().toISOString().slice(0, 10), e.id);
      await fsp.mkdir(keep, { recursive: true, mode: 0o700 });
      await fsp.rename(e.local, path.join(keep, e.name)).catch(() => {});
    } else {
      await fsp.chmod(e.local, 0o600).catch(() => {});
    }
    await fsp.rm(dir, { recursive: true, force: true });
  } catch (err) { /* left there */ }
  list.delete(e.id);
  changed();
  console.log(`osada desktop: ${e.name} ${why}`);
  return true;
}

/* ---- for the windows ---- */

async function done(id) { const e = list.get(id); return e ? finish(e, 'done') : true; }
async function again(id) { const e = list.get(id); if (e) { e.seen = false; e.unknown = false; e.opened = now(); await launch(e); changed(); } }
function show(id) { const e = list.get(id); if (e) shell.showItemInFolder(e.local); }
async function finishAll() { let ok = true; for (const e of [...list.values()]) ok = (await finish(e, 'finished').catch(() => false)) && ok; return ok; }

/* ---- after a restart: what was open, its saves up, and watched again ---- */

async function recover() {
  let saved = [];
  try { saved = JSON.parse(fs.readFileSync(STATE(), 'utf8')); } catch (err) { /* none */ }
  for (const e of saved) {
    if (!e || !e.id || !fs.existsSync(e.local || '')) continue;
    if (e.server !== config.server) { continue; }
    e.opened = now();
    e.seen = false;
    e.unknown = false;
    e.lockAt = 0;
    list.set(e.id, e);
    watch(e);
    if (e.mode === 'edit') { e.mtime = -1; schedule(e, 1000); }
  }
  // what was put away a week ago and more
  try {
    const base = path.join(ROOT(), 'closed');
    for (const d of await fsp.readdir(base)) {
      if (Date.parse(d) < now() - KEEP_DAYS * 86400000) await fsp.rm(path.join(base, d), { recursive: true, force: true });
    }
  } catch (err) { /* none */ }
  if (list.size) changed();
}

function start(h) {
  hooks = Object.assign(hooks, h);
  if (!ticking) ticking = setInterval(() => tick().catch(err => console.error('osada desktop:', err)), POLL_MS);
}

module.exports = { start, begin, find, done, again, show, finishAll, recover, snapshot, count: () => list.size, idOf, LOCK_SECS };
