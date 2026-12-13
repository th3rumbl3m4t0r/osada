/* osada desktop's test of its synced folders (Round 57), node 22: the app on an osada server (a
   drop-in in the same container), signed in there; settings → synced folders sets osada-sync up
   (a WebDAV password of its own), adds a folder, a file goes both ways, the folder is let go.
     node test_sync.js <server> <admin> <password> <a folder here, not there yet> */
'use strict';
const fs = require('fs');
const path = require('path');
const [SERVER, NAME, PW, DIR] = process.argv.slice(2);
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
const raw = p => `fetch('/api/raw/home/${p}', {cache: 'no-store'}).then(async r => r.ok ? await r.text() : 'HTTP ' + r.status)`;
const msg = "document.getElementById('syncMsg').textContent";
const idle = "!document.getElementById('syncNow').disabled || !document.getElementById('syncMsg').textContent.endsWith('…')";

(async () => {
  const p = await page(SERVER, 60);
  check('the server window', !!p, p);
  if (!p) process.exit(1);
  const s = session(p.webSocketDebuggerUrl);
  check('the server\'s sign-in page', await s.until("location.pathname.startsWith('/signin') && !!document.querySelector('#si-name')", 60), await s.js('location.href').catch(e => String(e)));
  // twice at most: on a busy machine the page may not have taken the first (its script not ready)
  let signed = false;
  for (let i = 0; i < 2 && !signed; i++) {
    await s.until("!!document.querySelector('#si-name')", 30);
    await s.js("document.querySelector('#si-name').value = ''; document.querySelector('#si-pw').value = ''; document.querySelector('#si-name').focus()"); await s.type(NAME);
    await s.js("document.querySelector('#si-pw').focus()"); await s.type(PW);
    await s.enter();
    signed = await s.until("location.pathname === '/' || location.pathname.startsWith('/files')", 60);
  }
  check('signed in, in the app', signed, await s.js('location.href'));
  await s.js('window.OsadaDesktop.settings()');
  const sp = await page('osada-app://app/settings.html', 30);
  check('the settings', !!sp);
  if (!sp) process.exit(1);
  const t = session(sp.webSocketDebuggerUrl);
  const st0 = await t.until("(t => t.includes('not set up') ? t : null)(document.getElementById('syncState').textContent)", 20);
  check('synced folders: osada-sync is there, not set up', !!st0, await t.js("document.getElementById('syncState').textContent"));
  check('… only "set up" (no folders to add yet)', await t.js("!document.getElementById('syncSetupRow').hidden && document.getElementById('syncAddForm').hidden"));
  await t.js("document.getElementById('syncSetup').click()");
  const st1 = await t.until(`(t => t.includes('${NAME} at ') ? t : null)(document.getElementById('syncState').textContent)`, 60);
  check('set up: a WebDAV password of its own, signed in', !!st1, [await t.js("document.getElementById('syncState').textContent"), await t.js(msg)]);
  const pws = await s.js("fetch('/api/account/dav-passwords', {headers: {'x-shelf': '1'}}).then(r => r.json())");
  check('… "osada-sync on <computer>" in the account\'s WebDAV passwords', JSON.stringify(pws).includes('osada-sync on '), pws);
  check('… the folder form now, no "set up"', await t.js("document.getElementById('syncSetupRow').hidden && !document.getElementById('syncAddForm').hidden"));
  check('… no systemd user session here: no checkbox, the hint instead', await t.js("document.getElementById('syncSvcRow').hidden && !document.getElementById('syncRc').hidden && document.getElementById('syncRc').textContent.includes('osada-sync run')"), await t.js("document.getElementById('syncRc').textContent"));

  fs.mkdirSync(DIR, { recursive: true });
  fs.writeFileSync(path.join(DIR, 'here.txt'), 'made here\n');
  await t.js("document.getElementById('syncLocal').focus()"); await t.type(DIR);
  await t.js("document.getElementById('syncLocal').dispatchEvent(new Event('change'))");
  check('… "in osada" filled in from the folder\'s name', await t.js(`document.getElementById('syncRemote').value === 'Home/${path.basename(DIR)}'`), await t.js("document.getElementById('syncRemote').value"));
  await t.js("document.getElementById('syncRemote').value = 'Home/Test'");
  await t.js("document.getElementById('syncAdd').click()");
  const row = await t.until("(r => r && r.textContent.includes('Home/Test') && !document.getElementById('syncMsg').textContent.endsWith('…') ? r.textContent : null)(document.querySelector('#syncPairs tr'))", 90);
  check('a folder added: in the list', !!row, [await t.js("document.getElementById('syncPairs').textContent"), await t.js(msg)]);
  check('… its file in osada', (await s.until(`${raw('Test/here.txt')}.then(x => x === 'made here\\n' ? x : null)`, 30)) === 'made here\n', await s.js(raw('Test/here.txt')));

  const put = await s.js("fetch('/api/raw/home/Test/there.txt', {method: 'PUT', headers: {'x-shelf': '1'}, body: 'made there\\n'}).then(r => r.status)");
  check('a file made in osada', [200, 201, 204].includes(put), put);
  await sleep(1100);
  await t.js("document.getElementById('syncNow').click()");
  await t.until(`!(${msg}).endsWith('…') && (${msg}) !== ''`, 90);
  let got = ''; try { got = fs.readFileSync(path.join(DIR, 'there.txt'), 'utf8'); } catch (e) { got = String(e); }
  check('"sync now": here too', got === 'made there\n', [got, await t.js(msg)]);
  check('… the list says when', await t.js("!document.querySelector('#syncPairs tr').textContent.includes('not synced yet')"), await t.js("document.getElementById('syncPairs').textContent"));

  const stop = await t.js("(b => { if (!b) return false; b.click(); return true; })([...document.querySelectorAll('#syncPairs button')].find(b => b.textContent === 'stop syncing'))");
  check('"stop syncing" is there', stop);
  check('… the folder is gone from the list', await t.until(`(${idle}) && !document.getElementById('syncPairs').textContent.includes('Home/Test')`, 30), await t.js("document.getElementById('syncPairs').textContent"));
  check('… nothing deleted here', fs.existsSync(path.join(DIR, 'there.txt')) && fs.existsSync(path.join(DIR, 'here.txt')));
  check('… nor in osada', (await s.js(raw('Test/here.txt'))) === 'made here\n');
  check('… the hint is still there for the next', await t.js("!document.getElementById('syncAddForm').hidden && document.getElementById('syncPairs').textContent.includes('No folders yet')"));
  t.close(); s.close();
  process.exit(fails ? 1 : 0);
})().catch(e => { console.log('FAIL ' + e); process.exit(1); });
