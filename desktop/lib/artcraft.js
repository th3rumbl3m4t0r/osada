/* osada desktop (Round 46): ArtCraft's WordCraft saves an osada file opened in it by itself.

   WordCraft's AutoSave leaves a document it only opened alone (it waits for a first Save there);
   its control channel (WordCraft's docs/control-protocol.md: 127.0.0.1, one JSON object a line,
   a token first) gives the go-ahead as its AutoSave switch does. A file opened to edit in WordCraft
   is started with a port and a token of this app's (WORDCRAFT_CONTROL_PORT, WORDCRAFT_CONTROL_TOKEN);
   once the file is open there (ui.inspect: its documents), engine.execute file.autosave
   {value: true} for it. Each save it makes then goes up to osada as any other (lib/opened.js).
   WordCraft's File › Options › Agents › Allow Agent Control off: no channel, said once, nothing
   else changes. GridCraft's AutoSave is a switch it keeps between runs (on once: every .xlsx);
   DeckCraft has AutoRecover only: neither is asked anything. */
'use strict';
const net = require('net');
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const apps = require('./apps');

// the programs with a control channel that turns AutoSave on for a document, and their env's prefix
const CRAFTS = { wordcraft: { env: 'WORDCRAFT', name: 'WordCraft' } };
const WAIT_MS = 60000;
const sleep = ms => new Promise(r => setTimeout(r, ms));

/* which of them a program (its .desktop entry) is, or null */
function craftOf(entry) {
  if (!entry) return null;
  const exe = path.basename(apps.words(entry.exec || '')[0] || '').toLowerCase();
  const id = String(entry.id || '').toLowerCase();
  for (const k of Object.keys(CRAFTS)) if (exe === k || id.includes(k)) return k;
  return null;
}

function freePort() {
  return new Promise((resolve, reject) => {
    const s = net.createServer();
    s.on('error', reject);
    s.listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => resolve(p)); });
  });
}

/* for a launch to edit: the env that gives it a channel of this app's (null: not one of them) */
async function prepare(entry) {
  const k = craftOf(entry);
  if (!k) return null;
  const port = await freePort();
  const token = crypto.randomBytes(32).toString('hex');
  const c = CRAFTS[k];
  return { craft: k, name: c.name, port, token, env: { [`${c.env}_CONTROL_PORT`]: String(port), [`${c.env}_CONTROL_TOKEN`]: token } };
}

/* a JSON-lines connection: call(method, params) → its answer ({ok, result} | {ok: false, error}) */
function connect(port) {
  return new Promise((resolve, reject) => {
    const sock = net.connect({ host: '127.0.0.1', port });
    const wait = new Map();
    let n = 0, buf = '';
    sock.setEncoding('utf8');
    sock.once('connect', () => {
      sock.removeListener('error', reject);
      sock.on('error', () => {});
      resolve({
        call(method, params, ms = 10000) {
          const id = ++n;
          return new Promise((res, rej) => {
            const t = setTimeout(() => { wait.delete(id); rej(new Error(`no answer to ${method}`)); }, ms);
            wait.set(id, a => { clearTimeout(t); res(a); });
            sock.write(JSON.stringify(params === undefined ? { id, method } : { id, method, params }) + '\n');
          });
        },
        end() { sock.end(); },
      });
    });
    sock.once('error', reject);
    sock.on('data', d => {
      buf += d;
      for (let i; (i = buf.indexOf('\n')) >= 0;) {
        const line = buf.slice(0, i); buf = buf.slice(i + 1);
        let a; try { a = JSON.parse(line); } catch (e) { continue; }
        const f = a && wait.get(a.id);
        if (f) { wait.delete(a.id); f(a); }
      }
    });
    sock.on('close', () => { for (const f of wait.values()) f({ ok: false, error: 'the channel closed' }); wait.clear(); });
  });
}

const same = (a, b) => { try { return fs.realpathSync(a) === fs.realpathSync(b); } catch (e) { return path.resolve(a) === path.resolve(b); } };

/* AutoSave on for the file, once it is open there: its document's id, or an Error */
async function autosave(ctl, file, waitMs = WAIT_MS) {
  const end = Date.now() + waitMs;
  let c = null;
  while (!c) {
    try { c = await connect(ctl.port); } catch (e) {
      if (Date.now() > end) throw new Error(`${ctl.name} did not answer on its control channel (File › Options › Agents › Allow Agent Control)`);
      await sleep(500);
    }
  }
  try {
    const a = await c.call('auth', { token: ctl.token });
    if (!a.ok) throw new Error(`${ctl.name} refused this app: ${a.error || 'not signed in'}`);
    let docsSeen = false;
    while (Date.now() < end) {
      const i = await c.call('ui.inspect');
      const docs = i.ok && i.result && Array.isArray(i.result.documents) ? i.result.documents : null;
      if (docs) docsSeen = true;
      const d = docs && docs.find(x => x && x.path && same(String(x.path), file));
      // (a WordCraft that lists no documents: the one it shows, which is the file)
      if (d || (!docsSeen && i.ok && Date.now() > end - waitMs + 8000)) {
        const r = await c.call('engine.execute', d ? { command: 'file.autosave', params: { value: true }, doc: d.id } : { command: 'file.autosave', params: { value: true } });
        if (!r.ok) throw new Error(`${ctl.name}: AutoSave not on: ${r.error || 'refused'}`);
        return d ? d.id : null;
      }
      await sleep(700);
    }
    throw new Error(`${ctl.name}: the file did not open there in ${Math.round(waitMs / 1000)} s`);
  } finally { c.end(); }
}

module.exports = { craftOf, prepare, autosave, CRAFTS };
