/* osada desktop's test of its server window (Round 28), node 22: the app on an osada server (a
   drop-in in the same container), signed in there, a file edited in the server's office inside the
   app, saved by itself to the server.
     node test_server.js <server> <admin> <password> <an .odt to put there> */
'use strict';
const fs = require('fs');
const { execFileSync } = require('child_process');
const [SERVER, NAME, PW, FILE] = process.argv.slice(2);
let fails = 0;
const check = (name, ok, extra) => { console.log((ok ? 'ok   ' : 'FAIL ') + name + (ok || extra === undefined ? '' : '  -- ' + JSON.stringify(extra).slice(0, 400))); if (!ok) fails++; };
const sleep = ms => new Promise(r => setTimeout(r, ms));

async function page(prefix, secs) {
  for (let i = 0; i < secs * 2; i++) {
    try {
      const l = await (await fetch('http://127.0.0.1:9222/json')).json();
      const p = l.find(x => x.type === 'page' && x.url.startsWith(prefix));
      if (p) return p;
    } catch (e) { /* not yet */ }
    await sleep(500);
  }
  return null;
}
function session(url) {
  const ws = new WebSocket(url);
  let n = 0; const wait = new Map();
  const open = new Promise(r => { ws.onopen = r; });
  ws.onmessage = m => { const d = JSON.parse(m.data); if (d.id && wait.has(d.id)) { wait.get(d.id)(d); wait.delete(d.id); } };
  const cmd = async (method, params) => { await open; return new Promise((res, rej) => { const id = ++n; wait.set(id, res); setTimeout(() => rej(new Error('no answer: ' + method)), 60000); ws.send(JSON.stringify({ id, method, params })); }); };
  const js = async expr => {
    const r = await cmd('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.result.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails).slice(0, 300));
    return r.result.result.value;
  };
  const until = async (expr, secs) => { for (let i = 0; i < secs * 2; i++) { try { const v = await js(expr); if (v) return v; } catch (e) { /* not yet */ } await sleep(500); } return false; };
  const type = text => cmd('Input.insertText', { text });
  const enter = async () => { for (const type of ['keyDown', 'keyUp']) await cmd('Input.dispatchKeyEvent', { type, key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: type === 'keyDown' ? '\r' : undefined }); };
  return { cmd, js, until, type, enter, close: () => ws.close() };
}
const api = (method, url, body) => `fetch(${JSON.stringify(url)}, {method: ${JSON.stringify(method)}, headers: {'content-type': 'application/json', 'x-shelf': '1'}${body !== undefined ? ', body: ' + JSON.stringify(JSON.stringify(body)) : ''}}).then(async r => [r.status, await r.json().catch(() => null)])`;
const ev = code => `window.officeTest.ask('eval', {code: ${JSON.stringify(code)}}).then(r => r.value)`;

(async () => {
  const p = await page(SERVER, 60);
  check('the server window', !!p, p);
  if (!p) process.exit(1);
  const s = session(p.webSocketDebuggerUrl);
  check('the server\'s sign-in page', await s.until("location.pathname.startsWith('/signin') && !!document.querySelector('#si-name')", 60), await s.js('location.href').catch(e => String(e)));
  await s.js("document.querySelector('#si-name').focus()"); await s.type(NAME);
  await s.js("document.querySelector('#si-pw').focus()"); await s.type(PW);
  await s.enter();
  check('signed in, in the app', await s.until("location.pathname === '/' || location.pathname.startsWith('/files')", 20), await s.js('location.href'));
  // the office site on the drop-in (as office28.py makes it)
  const ov = (await s.js(api('GET', '/api/admin/overview')))[1];
  const pl = ov.placement;
  pl.modules.zetaoffice = { kind: 'web', title: 'office', node: ov.me, site: { names: [], under_web: true, office: true, content: { kind: 'static' }, headers: { 'Cross-Origin-Opener-Policy': 'same-origin', 'Cross-Origin-Embedder-Policy': 'require-corp' } } };
  check('the office suite on the server', (await s.js(api('POST', '/api/admin/placement', pl)))[0] === 200);
  const bytes = [...fs.readFileSync(FILE)];
  check('a document on the server', [200, 201].includes(await s.js(`fetch('/api/raw/home/srv.odt', {method: 'PUT', headers: {'x-shelf': '1'}, body: new Uint8Array(${JSON.stringify(bytes)})}).then(r => r.status)`)));
  // osada's edit: the office, in the app's window
  await s.cmd('Page.navigate', { url: SERVER + '/edit/home/srv.odt' });
  const href = await s.until("location.pathname.startsWith('/web/') ? location.href : null", 30);
  check('edit goes to the server\'s office', !!href, await s.js('location.href'));
  await s.cmd('Page.navigate', { url: 'about:blank' });
  await sleep(500);
  await s.cmd('Page.navigate', { url: href.split('#')[0] + '#test' });
  const ready = await s.until('window.officeTest && window.officeTest.state.ready', 300);
  check('LibreOffice shows it, in the app', ready, await s.js("document.getElementById('loading-text') && document.getElementById('loading-text').textContent").catch(e => String(e)));
  check('cross-origin isolated (the server\'s headers)', await s.js('window.crossOriginIsolated === true'));
  check('osada\'s header with view and share (a server file)', await s.js("!document.getElementById('view').hidden && !document.getElementById('share').hidden"));
  const etag0 = await s.js("fetch('/api/raw/home/srv.odt', {cache: 'no-store'}).then(r => r.headers.get('etag'))");
  await s.js(ev("(() => { const t = doc.getText(); let f = null; for (const p of t.createEnumeration()) { f = p; break; } t.insertTextPortion('Server ', [], f.getStart()); return 1; })()"));
  const saved = await s.until(`window.officeTest && !window.officeTest.state.modified && !window.officeTest.state.saving && fetch('/api/raw/home/srv.odt', {cache: 'no-store'}).then(r => r.headers.get('etag') !== ${JSON.stringify(etag0)})`, 60);
  let text = '';
  if (saved) {
    const b64 = await s.js("fetch('/api/raw/home/srv.odt', {cache: 'no-store'}).then(r => r.arrayBuffer()).then(b => { let s = ''; const u = new Uint8Array(b); for (let i = 0; i < u.length; i++) s += String.fromCharCode(u[i]); return btoa(s); })");
    fs.writeFileSync('/tmp/got.odt', Buffer.from(b64, 'base64'));
    text = execFileSync('python3', ['-c', 'import sys, zipfile, re; print(re.sub(r"<[^>]+>", " ", zipfile.ZipFile(sys.argv[1]).read("content.xml").decode()))', '/tmp/got.odt']).toString();
  }
  check('saved to the server by itself', saved && text.includes('Server head'), text.slice(-200));
  await s.js("document.getElementById('close').click()");
  check('close: back to the server\'s files', await s.until("location.pathname === '/files/home/'", 20), await s.js('location.href').catch(e => String(e)));
  s.close();
  process.exit(fails ? 1 : 0);
})().catch(e => { console.log('FAIL ' + e); process.exit(1); });
