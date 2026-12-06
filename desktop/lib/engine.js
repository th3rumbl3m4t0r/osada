/* osada desktop (Round 40): LibreOffice's files (soffice.js, .wasm, .data, .data.js.metadata) from
   this computer, not over the network, for osada's office in the app's windows.

   The office page (web/zetaoffice/office.js) reads its site's SHA256SUMS and asks (engine()): when
   the copy that came with the app is that one, its files come from osada-engine://e/bundled/; when
   osada has another (it was updated), the app fetches osada's once, checks it against the sums,
   keeps it (~/.cache/osada-desktop/engine/<id>/) and uses it from the next time on. */
'use strict';
const fs = require('fs');
const fsp = fs.promises;
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { Readable } = require('stream');
const { session } = require('electron');
const cfg = require('./config');

const SCHEME = 'osada-engine';
const FILES = ['soffice.js', 'soffice.wasm', 'soffice.data', 'soffice.data.js.metadata'];
const TYPES = { '.js': 'text/javascript; charset=utf-8', '.wasm': 'application/wasm', '.data': 'application/octet-stream', '.metadata': 'application/json' };
let bundledDir = '';
const fetching = new Map();

const cacheRoot = () => path.join(process.env.XDG_CACHE_HOME || path.join(os.homedir(), '.cache'), 'osada-desktop', 'engine');

function parseSums(text) {
  const m = new Map();
  for (const l of String(text || '').split('\n')) {
    const x = /^([0-9a-f]{64})\s+\*?(.+)$/.exec(l.trim());
    if (x) m.set(x[2].trim(), x[1]);
  }
  return m;
}

function hashFile(p) {
  return new Promise((ok, bad) => {
    const h = crypto.createHash('sha256');
    fs.createReadStream(p).on('data', d => h.update(d)).on('error', bad).on('end', () => ok(h.digest('hex')));
  });
}

/* the bundled files' checksums, worked out once per version of them */
async function bundledSums() {
  const out = {};
  const kept = cfg.config.engine || {};
  let dirty = false;
  for (const f of FILES) {
    const p = path.join(bundledDir, f);
    let st;
    try { st = await fsp.stat(p); } catch (e) { return null; }
    const key = `${f}:${st.size}:${Math.floor(st.mtimeMs)}`;
    if (kept[f] && kept[f].key === key) { out[f] = kept[f].sha; continue; }
    out[f] = await hashFile(p);
    kept[f] = { key, sha: out[f] };
    dirty = true;
  }
  if (dirty) { cfg.config.engine = kept; cfg.save(); }
  return out;
}

const idOf = want => want.get('soffice.wasm').slice(0, 16) + '-' + want.get('soffice.data').slice(0, 8);

/* where the office page takes the engine from: an osada-engine:// address, or '' (from osada) */
async function engineFor(siteUrl, sumsText) {
  const want = parseSums(sumsText);
  if (!FILES.every(f => want.has(f))) return '';
  const mine = await bundledSums();
  if (mine && FILES.every(f => mine[f] === want.get(f))) return `${SCHEME}://e/bundled/`;
  const id = idOf(want);
  if (fs.existsSync(path.join(cacheRoot(), id, 'complete'))) return `${SCHEME}://e/${id}/`;
  if (!fetching.has(id)) {
    fetching.set(id, fetchEngine(siteUrl, want, id).catch(e => console.error('osada desktop: the engine', e.message)).finally(() => fetching.delete(id)));
  }
  return '';
}

async function fetchEngine(siteUrl, want, id) {
  const root = cacheRoot();
  const tmp = path.join(root, `.${id}.${process.pid}`);
  await fsp.rm(tmp, { recursive: true, force: true });
  await fsp.mkdir(tmp, { recursive: true });
  for (const f of FILES) {
    const r = await session.defaultSession.fetch(new URL(f, siteUrl).href, { credentials: 'include', cache: 'no-store' });
    if (!r.ok) throw new Error(`${f}: ${r.status}`);
    const h = crypto.createHash('sha256');
    const out = fs.createWriteStream(path.join(tmp, f));
    for await (const chunk of Readable.fromWeb(r.body)) { h.update(chunk); if (!out.write(chunk)) await new Promise(ok => out.once('drain', ok)); }
    await new Promise((ok, bad) => out.end(err => (err ? bad(err) : ok())));
    if (h.digest('hex') !== want.get(f)) throw new Error(`${f}: not what osada's SHA256SUMS says`);
  }
  await fsp.writeFile(path.join(tmp, 'complete'), new Date().toISOString());
  // only the newest is kept
  for (const d of await fsp.readdir(root).catch(() => [])) if (!d.startsWith('.')) await fsp.rm(path.join(root, d), { recursive: true, force: true });
  await fsp.rename(tmp, path.join(root, id));
  console.log(`osada desktop: osada's office engine ${id} kept for next time`);
}

/* osada-engine://e/<bundled|id>/<file> */
async function serve(req) {
  const u = new URL(req.url);
  const [key, file] = u.pathname.replace(/^\/+/, '').split('/');
  if (!FILES.includes(file) || !/^(bundled|[0-9a-f]{16}-[0-9a-f]{8})$/.test(key || '')) return new Response('not here', { status: 404 });
  const p = key === 'bundled' ? path.join(bundledDir, file) : path.join(cacheRoot(), key, file);
  let st;
  try { st = await fsp.stat(p); } catch (e) { return new Response('not here', { status: 404 }); }
  return new Response(Readable.toWeb(fs.createReadStream(p)), {
    headers: {
      'content-type': TYPES[path.extname(file)] || 'application/octet-stream',
      'content-length': String(st.size),
      'access-control-allow-origin': '*',
      'cross-origin-resource-policy': 'cross-origin',
      'cache-control': 'max-age=31536000, immutable',
    },
  });
}

function init(dir) { bundledDir = dir; }

module.exports = { SCHEME, init, serve, engineFor, parseSums };
