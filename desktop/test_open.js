/* osada desktop 0.2.0's test (Round 40), node 22, in test-open.sh's container. The app on an osada
   there: signed in, it pairs itself (a desktop password); a text file opened in a program (the
   stand-in fake-edit) is locked on osada while it is open, osada's pages cannot write it meanwhile,
   the program's save goes up, the lock ends with the program; someone else's lock asks first (read
   only, a copy); open with, remembered for one file; the app's windows (open files, settings);
   LibreOffice's engine from the app (osada-engine://) in osada's office in a window of the app.
     node test_open.js <server> <admin> <password> <an .odt> */
'use strict';
const fs = require('fs');
const { execFileSync } = require('child_process');
const [SERVER, NAME, PW, ODT] = process.argv.slice(2);
const ANSWERS = process.env.OSADA_TEST_ANSWERS;
let fails = 0;
const check = (name, ok, extra) => { console.log((ok ? 'ok   ' : 'FAIL ') + name + (ok || extra === undefined ? '' : '  -- ' + JSON.stringify(extra).slice(0, 400))); if (!ok) fails++; };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const readOr = f => { try { return fs.readFileSync(f, 'utf8'); } catch (e) { return ''; } };
const waitFor = async (fn, secs) => { for (let i = 0; i < secs * 2; i++) { try { const v = await fn(); if (v) return v; } catch (e) { /* not yet */ } await sleep(500); } return false; };

async function pages() { return (await fetch('http://127.0.0.1:9222/json')).json(); }
async function page(test, secs) {
  return waitFor(async () => (await pages()).find(x => x.type === 'page' && test(x.url)), secs);
}
function session(url) {
  const ws = new WebSocket(url);
  let n = 0; const wait = new Map();
  const open = new Promise(r => { ws.onopen = r; });
  ws.onmessage = m => { const d = JSON.parse(m.data); if (d.id && wait.has(d.id)) { wait.get(d.id)(d); wait.delete(d.id); } };
  const cmd = async (method, params) => { await open; return new Promise((res, rej) => { const id = ++n; wait.set(id, res); setTimeout(() => rej(new Error('no answer: ' + method)), 90000); ws.send(JSON.stringify({ id, method, params })); }); };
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
const rawUrl = p => '/api/raw/home/' + encodeURIComponent(p);
const getText = p => `fetch(${JSON.stringify(rawUrl(p))}, {cache: 'no-store'}).then(async r => [r.status, await r.text()])`;
const putText = (p, t) => `fetch(${JSON.stringify(rawUrl(p))}, {method: 'PUT', headers: {'x-shelf': '1'}, body: ${JSON.stringify(t)}}).then(async r => [r.status, await r.text()])`;
const openIt = req => `window.OsadaDesktop.open(${JSON.stringify(req)}).then(() => 'asked')`;
const answer = (...a) => fs.appendFileSync(ANSWERS, a.map(x => x + '\n').join(''));
const menuPick = (...a) => fs.appendFileSync(process.env.OSADA_TEST_MENU, a.map(x => x + '\n').join(''));
const menus = () => readOr('/tmp/app.log').split('\n').filter(l => l.startsWith('osada desktop test: menu'));
const asked = what => readOr('/tmp/app.log').split('\n').filter(l => l.startsWith('osada desktop test: asked') && l.includes(what));

/* osada over WebDAV, as someone else would be (a second desktop password of the admin's) */
let dav = null;
const davReq = (method, p, headers = {}, body) => fetch(SERVER + p, { method, headers: { authorization: 'Basic ' + Buffer.from(dav.user + ':' + dav.password).toString('base64'), ...headers }, body });
const who = async p => (await davReq('GET', '/api/desktop/who/home/' + encodeURIComponent(p))).json();
const lockIt = async (p, owner) => {
  const r = await davReq('LOCK', '/dav/~home/' + encodeURIComponent(p), { 'content-type': 'application/xml', timeout: 'Second-600', depth: '0' },
    `<?xml version="1.0" encoding="utf-8"?><D:lockinfo xmlns:D="DAV:"><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype><D:owner>${owner}</D:owner></D:lockinfo>`);
  return [r.status, r.headers.get('lock-token')];
};

(async () => {
  const p = await page(u => u.startsWith(SERVER), 60);
  check('the server window', !!p, p);
  if (!p) process.exit(1);
  const s = session(p.webSocketDebuggerUrl);
  check('the server\'s sign-in page', await s.until("location.pathname.startsWith('/signin') && !!document.querySelector('#si-name')", 60), await s.js('location.href').catch(e => String(e)));
  await s.js("document.querySelector('#si-name').focus()"); await s.type(NAME);
  await s.js("document.querySelector('#si-pw').focus()"); await s.type(PW);
  await s.enter();
  check('signed in, in the app', await s.until("location.pathname === '/' || location.pathname.startsWith('/files')", 20), await s.js('location.href'));
  check('the bridge is there (OsadaDesktop)', await s.js("typeof window.OsadaDesktop === 'object' && window.OsadaDesktop.version"));
  // the office site on the drop-in (as office28.py makes it)
  const ov = (await s.js(api('GET', '/api/admin/overview')))[1];
  const pl = ov.placement;
  pl.modules.zetaoffice = { kind: 'web', title: 'office', node: ov.me, site: { names: [], under_web: true, office: true, content: { kind: 'static' }, headers: { 'Cross-Origin-Opener-Policy': 'same-origin', 'Cross-Origin-Embedder-Policy': 'require-corp' } } };
  check('the office suite on the server', (await s.js(api('POST', '/api/admin/placement', pl)))[0] === 200);
  // pairing: a desktop password of its own, made through the signed-in window
  const pws = await s.until(`fetch('/api/account/dav-passwords').then(r => r.json()).then(l => (l.passwords || l).length ? (l.passwords || l).map(x => x.name) : null)`, 30);
  check('paired by itself (a desktop password "osada desktop on …")', pws && pws.some(n => n.startsWith('osada desktop on ')), pws);
  const cfg = JSON.parse(readOr(process.env.HOME + '/.config/osada/config.json') || '{}');
  check('kept sealed, not as it is', cfg.user === NAME && /^(enc|plain):/.test(cfg.pw || ''), { user: cfg.user, pw: (cfg.pw || '').slice(0, 5) });
  const made = await s.js(api('POST', '/api/account/dav-passwords', { name: 'the test, as someone else' }));
  dav = made[1];
  check('a second password (the test\'s WebDAV)', made[0] === 200 && dav && dav.password && dav.password.startsWith('osd-'), made[0]);
  const me = (await s.js(api('GET', '/api/me')))[1];
  const office = me && me.office;
  check('osada says where its office is', !!office, me && Object.keys(me));

  // files
  for (const n of ['notes.txt', 'other.txt', 'third.txt']) check(`${n} on the server`, [200, 201].includes((await s.js(putText(n, `${n} as it was\n`)))[0]));
  const bytes = [...fs.readFileSync(ODT)];
  check('doc.odt on the server', [200, 201].includes(await s.js(`fetch('/api/raw/home/doc.odt', {method: 'PUT', headers: {'x-shelf': '1'}, body: new Uint8Array(${JSON.stringify(bytes)})}).then(r => r.status)`)));

  // 1. a program (.txt: Fake editor): locked while open, its save goes up
  await s.js(openIt({ loc: 'home', path: 'notes.txt', name: 'notes.txt', kind: 'text', office }));
  check('the program has it', await waitFor(() => readOr('/tmp/fake.log').includes('opened /root/.local/share/osada-desktop/open/'), 20), readOr('/tmp/fake.log'));
  const w1 = await who('notes.txt');
  check('locked on osada, in the program\'s name', w1.lock && w1.lock.app && w1.lock.app.includes('Fake editor') && w1.lock.user === NAME, w1);
  const refused = await s.js(putText('notes.txt', 'from the web\n'));
  check('osada\'s pages cannot write it meanwhile (423)', refused[0] === 423 && refused[1].includes('Fake editor'), refused);
  const lsd = await s.js("fetch('/api/ls/home/notes.txt').then(r => r.json())");
  check('osada\'s page shows it locked', JSON.stringify(lsd).includes('Fake editor'), lsd);
  const up = await waitFor(async () => { const r = await s.js(getText('notes.txt')); return r[1].includes('from the fake editor') ? r[1] : null; }, 20);
  check('the program\'s save went up', up === 'notes.txt as it was\nfrom the fake editor\n', up || (await s.js(getText('notes.txt'))));
  const fw = await page(u => u.startsWith('osada-app://app/files.html'), 10);
  if (fw) {
    const f = session(fw.webSocketDebuggerUrl);
    check('the open files window lists it', await f.until("document.body.innerText.includes('notes.txt')", 10), await f.js('document.body.innerText').catch(e => String(e)));
    f.close();
  } else check('the open files window', false, (await pages()).map(x => x.url));

  // 2. someone else has it: asked first; read only
  const l2 = await lockIt('other.txt', 'someone: LibreOffice on elsewhere');
  check('someone locks other.txt (WebDAV)', l2[0] === 200 && !!l2[1], l2[0]);
  answer('Open read only');
  await s.js(openIt({ loc: 'home', path: 'other.txt', name: 'other.txt', kind: 'text', office }));
  check('asked: other.txt is open', await waitFor(() => asked('other.txt is open').length, 15), readOr('/tmp/app.log').slice(-600));
  check('… read only: the program has a read only copy', await waitFor(() => readOr('/tmp/fake.log').includes('opened /root/.local/share/osada-desktop/read-only/'), 15), readOr('/tmp/fake.log'));
  await waitFor(() => readOr('/tmp/fake.log').includes('saved /root/.local/share/osada-desktop/read-only/'), 10);
  await sleep(4000);
  check('… its changes stay here', (await s.js(getText('other.txt')))[1] === 'other.txt as it was\n', await s.js(getText('other.txt')));

  // 3. … a copy
  const l3 = await lockIt('third.txt', 'someone: LibreOffice on elsewhere');
  check('someone locks third.txt', l3[0] === 200, l3[0]);
  answer('Open a copy');
  await s.js(openIt({ loc: 'home', path: 'third.txt', name: 'third.txt', kind: 'text', office }));
  const copied = await waitFor(async () => { const r = await s.js(getText('third (copy).txt')); return r[0] === 200 && r[1].includes('from the fake editor') ? r[1] : null; }, 25);
  check('… a copy: "third (copy).txt", the program\'s save in it', copied === 'third.txt as it was\nfrom the fake editor\n', copied || (await s.js(getText('third (copy).txt'))));
  check('… third.txt as it was', (await s.js(getText('third.txt')))[1] === 'third.txt as it was\n');
  const w3 = await who('third (copy).txt');
  check('… the copy locked by this computer', w3.lock && w3.lock.app.includes('Fake editor'), w3);

  // 4. open with (asked), remembered for this file
  const p4 = await s.js(putText('fourth.txt', 'four\n'));
  check('fourth.txt', [200, 201].includes(p4[0]));
  // (its promise ends once chosen: not waited for)
  await s.js(`window.OsadaDesktop.open(${JSON.stringify({ loc: 'home', path: 'fourth.txt', name: 'fourth.txt', kind: 'text', office, ask: true })}); 'asked'`);
  const ow = await page(u => u.startsWith('osada-app://app/openwith.html'), 15);
  check('open with: its window', !!ow, (await pages()).map(x => x.url));
  if (ow) {
    const o = session(ow.webSocketDebuggerUrl);
    const shown = await o.until("document.getElementById('app').options.length && [...document.getElementById('app').options].map(x => x.textContent).join('|')", 10);
    check('… the programs for text/plain listed (Fake editor)', String(shown).includes('Fake editor'), shown);
    await o.js("document.querySelector('input[name=how][value=osada]').checked = true; document.querySelector('input[name=keep][value=file]').checked = true; document.getElementById('go').click(); 1").catch(() => {});
    o.close();
    const vw = await page(u => u.startsWith(SERVER + '/view/home/fourth.txt'), 15);
    check('… in osada: osada\'s page of the file in a window', !!vw, (await pages()).map(x => x.url));
    const c2 = JSON.parse(readOr(process.env.HOME + '/.config/osada/config.json') || '{}');
    const keyed = Object.entries((c2.open || {}).files || {}).find(([k]) => k.endsWith('\nhome\nfourth.txt'));
    check('… remembered for this file only', keyed && keyed[1].how === 'osada' && c2.open.types.txt.how === 'program', c2.open);
    if (vw) { const v = session(vw.webSocketDebuggerUrl); await v.js('window.close()').catch(() => {}); v.close(); }
  }

  // 4b. (Round 46) "ask each time" for a type (it was taken for nothing set): asked when the page
  // hands a file over, when a click in the list opens it, and on the way to the office
  const settingsPage = async () => { await s.js('window.OsadaDesktop.settings()'); const w = await page(u => u.startsWith('osada-app://app/settings.html'), 10); return w ? session(w.webSocketDebuggerUrl) : null; };
  const owClose = async () => { const w = await page(u => u.startsWith('osada-app://app/openwith.html'), 15); if (w) { const o = session(w.webSocketDebuggerUrl); await o.js('window.close()').catch(() => {}); o.close(); await waitFor(async () => !(await pages()).some(x => x.id === w.id), 10); } return !!w; };
  const st = await settingsPage();
  if (st) {
    await st.until('window.osadaApp && window.osadaApp.settings && 1', 10);
    await st.js("Promise.all([window.osadaApp.settings.type('txt', {how: 'ask'}), window.osadaApp.settings.type('docx', {how: 'ask'})]).then(() => 1)");
    await st.js('location.reload(); 1').catch(() => {});
    await sleep(1500);
    const sel = await st.until("(() => { const l = [...document.querySelectorAll('select')].filter(x => x.value === 'ask'); return l.length >= 2 && [...l[0].options].map(o => o.textContent).join('|'); })()", 10);
    check('settings: "ask each time" kept and shown (txt, docx)', sel && sel.includes('ask each time') && sel.includes('default:'), sel || (await st.js("[...document.querySelectorAll('select')].map(x => x.value).join(',')").catch(e => String(e))));
    const c4 = JSON.parse(readOr(process.env.HOME + '/.config/osada/config.json') || '{}');
    check('… in the config: {how: ask}', c4.open && c4.open.types.txt.how === 'ask' && c4.open.types.docx.how === 'ask', c4.open);
    check('… the page hands it to the app (how: program)', (await s.js(`window.OsadaDesktop.how(${JSON.stringify({ loc: 'home', path: 'fifth.txt', name: 'fifth.txt', kind: 'text', office })})`)) === 'program');
    check('fifth.txt', [200, 201].includes((await s.js(putText('fifth.txt', 'five\n')))[0]));
    await s.js(`window.OsadaDesktop.open(${JSON.stringify({ loc: 'home', path: 'fifth.txt', name: 'fifth.txt', kind: 'text', office })}); 'handed'`);
    check('… handed over (no ask in it): asked which way', await owClose(), (await pages()).map(x => x.url));
    await s.cmd('Page.navigate', { url: SERVER + '/files/home/' });
    const fl = await s.until("(() => { const a = [...document.querySelectorAll('a')].find(a => a.getAttribute('href') === '/view/home/fifth.txt'); if (a) { a.click(); return true; } return false; })()", 20);
    check('… a click on fifth.txt in the list: asked', fl && await owClose(), (await pages()).map(x => x.url));
    check('… nothing opened (closed without a choice)', !readOr('/tmp/fake.log').includes('fifth.txt'), readOr('/tmp/fake.log'));
    await s.js(`location.assign(${JSON.stringify(office)} + '?' + new URLSearchParams({ loc: 'home', path: 'letter.docx', back: '/files/home/' }))`).catch(() => {});
    check('… on the way to the office (.docx): asked, not osada\'s office', await owClose() && !(await pages()).some(x => x.url.includes('letter.docx') && x.url.includes('loc=')), (await pages()).map(x => x.url));
    await st.js("Promise.all([window.osadaApp.settings.type('txt', {how: 'program', app: 'fake-edit.desktop'}), window.osadaApp.settings.type('docx', null)]).then(() => 1)");
    await st.js('window.close()').catch(() => {});
    st.close();
  } else check('settings: its window', false, (await pages()).map(x => x.url));

  // 4c. (Round 46) the list's right-click menu: every way to open the file here, and the list's own
  // items; WordCraft (ArtCraft; the stand-in speaks its control channel) with AutoSave on for it
  check('letter.docx on the server', [200, 201].includes(await s.js(`fetch('/api/raw/home/letter.docx', {method: 'PUT', headers: {'x-shelf': '1'}, body: new Uint8Array(${JSON.stringify(bytes)})}).then(r => r.status)`)));
  await s.cmd('Page.navigate', { url: SERVER + '/files/home/' });
  await s.until("[...document.querySelectorAll('a')].some(a => a.getAttribute('href') === '/view/home/letter.docx')", 20);
  check('the list: no "on this computer" button any longer', !(await s.js("[...document.querySelectorAll('button')].some(b => b.textContent.trim() === 'on this computer')")));
  const rclick = name => s.js(`(() => { const a = [...document.querySelectorAll('a')].find(a => a.getAttribute('href') === '/view/home/' + ${JSON.stringify(name)}); const t = a ? a.closest('tr') : document.querySelector('.listwrap'); t.dispatchEvent(new MouseEvent('contextmenu', {bubbles: true, cancelable: true, button: 2, clientX: 300, clientY: 300})); return 1; })()`);
  menuPick('open in WordCraft');
  await rclick('letter.docx');
  const ml = await waitFor(() => menus().find(l => l.includes('letter') || l.includes('open in WordCraft')), 10);
  check('right click on letter.docx: its menu, every way to open it and the list\'s items', ml && ml.includes('[open | ') && ['open in office', 'open in WordCraft', 'open as the system does', 'open with…', 'download', 'rename', 'move', 'delete', 'osada desktop settings'].every(x => ml.includes(x)), ml || menus());
  check('… "open in WordCraft": WordCraft has it, with a control channel of the app\'s', await waitFor(() => /opened \S+\/letter\.docx control=\d+ token=yes/.test(readOr('/tmp/wc.log')), 20), readOr('/tmp/wc.log'));
  check('… AutoSave on for it there (file.autosave true, its document)', await waitFor(() => /autosave \S+\/letter\.docx doc 3 value True/.test(readOr('/tmp/wc.log')), 40), readOr('/tmp/wc.log'));
  check('… the app says so', await waitFor(() => readOr('/tmp/app.log').includes('WordCraft: AutoSave on for letter.docx'), 10), readOr('/tmp/app.log').split('\n').filter(l => /WordCraft/.test(l)));
  const wl = await who('letter.docx');
  check('… locked on osada, in WordCraft\'s name', wl.lock && wl.lock.app && wl.lock.app.includes('WordCraft'), wl);
  menuPick('rename');
  await rclick('fourth.txt');
  const rn = await s.until("(() => { const i = document.querySelector('input.wide'); return i && i.value; })()", 10);
  check('right click, rename: the page asks the new name', rn === 'fourth.txt', rn);
  await s.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'cancel').click(); 1").catch(() => {});
  menuPick('(nothing)');
  await rclick('');
  const mb = await waitFor(() => menus().length >= 3 && menus()[menus().length - 1], 10);
  check('right click on the list\'s empty part: new …', mb && mb.includes('folder') && mb.includes('markdown (.md)') && !mb.includes('rename'), mb);

  // 5. the programs end: saved, unlocked
  fs.writeFileSync('/tmp/fake-exit', '');
  const freed = await waitFor(async () => { const w = await who('notes.txt'); return !w.lock; }, 30);
  check('notes.txt unlocked when the program ended', freed, await who('notes.txt'));
  check('… the copy too', await waitFor(async () => !(await who('third (copy).txt')).lock, 20), await who('third (copy).txt'));
  check('… letter.docx when WordCraft ended', await waitFor(async () => !(await who('letter.docx')).lock, 30), await who('letter.docx'));
  check('… osada\'s pages write it again', (await s.js(putText('notes.txt', 'from the web\n')))[0] === 200);
  const o2 = await who('other.txt');
  check('… someone\'s lock on other.txt is theirs still', o2.lock && o2.lock.app.includes('LibreOffice'), o2);
  await davReq('UNLOCK', '/dav/~home/other.txt', { 'lock-token': l2[1] });
  await davReq('UNLOCK', '/dav/~home/third.txt', { 'lock-token': l3[1] });

  // 6. settings
  await s.js('window.OsadaDesktop.settings()');
  const sw = await page(u => u.startsWith('osada-app://app/settings.html'), 10);
  if (sw) {
    const t = session(sw.webSocketDebuggerUrl);
    const txt = await t.until("document.body.innerText.includes('fourth.txt') && document.body.innerText", 10);
    check('settings: paired, the types\' and the file\'s choices', txt && txt.includes(NAME) && txt.includes('fourth.txt') && /txt/.test(txt), txt || (await t.js('document.body.innerText').catch(e => String(e))));
    await t.js('window.close()').catch(() => {});
    t.close();
  } else check('settings: its window', false, (await pages()).map(x => x.url));

  // 7. LibreOffice's engine from the app
  const site = await s.js(`new URL('./', new URL(${JSON.stringify(office)}, location.href)).href`);
  const sums = await s.js(`fetch(${JSON.stringify(site + 'SHA256SUMS')}).then(r => r.text())`);
  const base = await s.js(`window.OsadaDesktop.engine(${JSON.stringify(site)}, ${JSON.stringify(sums)})`);
  check('the engine: the app\'s own is osada\'s (osada-engine://e/bundled/)', base === 'osada-engine://e/bundled/', base);
  const got = await s.js(`fetch(${JSON.stringify(base + 'soffice.js')}, {mode: 'cors'}).then(r => r.status + ' ' + r.headers.get('access-control-allow-origin'))`).catch(e => String(e));
  check('… served to osada\'s pages (cors)', got === '200 *', got);
  check('… not another one (other sums)', (await s.js(`window.OsadaDesktop.engine(${JSON.stringify(site)}, ${JSON.stringify(sums.replace(/^[0-9a-f]{8}/gm, '00000000'))})`)) === '', 'an address');
  check('… nor for another site', (await s.js(`window.OsadaDesktop.engine('https://example.org/web/zetaoffice/', ${JSON.stringify(sums)})`)) === '', 'an address');

  // 8. an .odt in osada (its office in a window of the app)
  await s.js(openIt({ loc: 'home', path: 'doc.odt', name: 'doc.odt', kind: 'doc', office }));
  const dw = await page(u => u.startsWith(SERVER) && u.includes('loc=home') && u.includes('doc.odt'), 20);
  check('the office in a window of the app', !!dw, (await pages()).map(x => x.url));
  if (dw) {
    const d = session(dw.webSocketDebuggerUrl);
    const ready = await d.until('window.officeTest && window.officeTest.state.ready', 300);
    check('LibreOffice shows it', ready, await d.js("document.getElementById('loading-text') && document.getElementById('loading-text').textContent").catch(e => String(e)));
    check('… cross-origin isolated', await d.js('window.crossOriginIsolated === true'));
    check('… LibreOffice\'s files from the app, not over the network', (await d.js('window.officeTest.engine')) === 'osada-engine://e/bundled/', await d.js("window.officeTest.engine + ' ' + JSON.stringify(window.officeTest.log.filter(l => l.includes('engine')))"));
    const net = await d.js("performance.getEntriesByType('resource').map(e => e.name).filter(n => /soffice\\.(wasm|data)$/.test(n))");
    check('… none of them from osada', !net.some(n => n.startsWith('http')), net);
    const t0 = await d.js('performance.now()');
    console.log(`     the office was ready ${Math.round(t0 / 1000)} s after its window opened`);
    await d.js("document.getElementById('close').click(); 1").catch(() => {});
    check('… close: its window goes', await waitFor(async () => !(await pages()).some(x => x.id === dw.id), 20));
    d.close();
  }

  // 8b. (Round 41) a click on the file in osada's list: the office in a window of its own, the list
  // stays; closing the file closes that window, nothing else opens (no office held in a frame)
  await s.cmd('Page.navigate', { url: SERVER + '/files/home/' });
  const link = await s.until("(() => { const a = [...document.querySelectorAll('a')].find(a => a.getAttribute('href') === '/view/home/doc.odt'); if (a) { a.click(); return true; } return false; })()", 20);
  check('a click on doc.odt in the list', link);
  const cw = await page(u => u.startsWith(SERVER) && u.includes('loc=home') && u.includes('doc.odt'), 20);
  check('… osada\'s office in a window of its own', !!cw, (await pages()).map(x => x.url));
  check('… to read (open: read only, the office\'s edit switch)', cw && /[?&]ro=1/.test(cw.url) && /[?&]w=1/.test(cw.url), cw && cw.url);
  check('… the list stays in the main window', await s.until("location.pathname === '/files/home/'", 15), await s.js('location.href'));
  check('… no office in a frame anywhere', !(await pages()).some(x => x.url.includes('embed=1')) && !(await s.js("!!document.querySelector('iframe')")), (await pages()).map(x => x.url));
  if (cw) {
    const c = session(cw.webSocketDebuggerUrl);
    await c.until('window.officeTest && window.officeTest.state.ready', 300);
    console.log(`     its window ${await c.js("window.outerWidth + 'x' + window.outerHeight + ' of ' + screen.availWidth + 'x' + screen.availHeight").catch(e => String(e))}`);
    check('… LibreOffice from the app in it', (await c.js('window.officeTest.engine')) === 'osada-engine://e/bundled/');
    const before = (await pages()).filter(x => x.type === 'page').length;
    await c.js("document.getElementById('close').click(); 1").catch(() => {});
    check('… closing the file closes its window', await waitFor(async () => !(await pages()).some(x => x.id === cw.id), 20));
    await sleep(3000);
    const after = await pages();
    check('… and opens nothing else', after.filter(x => x.type === 'page').length === before - 1 && !after.some(x => x.url.includes('/view/') || x.url.includes('embed=1')), after.map(x => x.url));
    c.close();
  }
  // (Round 43) a click on a .txt (set: the program): a read-only copy there, no lock
  await s.cmd('Page.navigate', { url: SERVER + '/files/home/' });
  const tl = await s.until("(() => { const a = [...document.querySelectorAll('a')].find(a => a.getAttribute('href') === '/view/home/other.txt'); if (a) { a.click(); return true; } return false; })()", 20);
  check('a click on other.txt (.txt: the program)', tl);
  check('… the program has a read-only copy', await waitFor(() => (readOr('/tmp/fake.log').match(/opened \/root\/.local\/share\/osada-desktop\/read-only\/[0-9a-f]+\/other.txt/g) || []).length >= 2, 20), readOr('/tmp/fake.log'));
  check('… not locked', !(await who('other.txt')).lock, await who('other.txt'));
  // edit (the list's edit: the office for it) is for changing it
  await s.js(`location.assign(${JSON.stringify(office)} + '?' + new URLSearchParams({ loc: 'home', path: 'doc.odt', back: '/files/home/' }))`).catch(() => {});
  const ew = await page(u => u.startsWith(SERVER) && u.includes('loc=home') && u.includes('doc.odt') && !/[?&]ro=1/.test(u), 20);
  check('edit: the office to change it (no ro)', !!ew, (await pages()).map(x => x.url));
  if (ew) { const e = session(ew.webSocketDebuggerUrl); await e.until('window.officeTest && window.officeTest.state.ready', 300); await e.js("document.getElementById('close').click(); 1").catch(() => {}); await waitFor(async () => !(await pages()).some(x => x.id === ew.id), 20); e.close(); }

  // the office opened from the file's page (back: that page): closing it opens no other office
  await s.js(`location.assign(${JSON.stringify(office)} + '?' + new URLSearchParams({ loc: 'home', path: 'doc.odt', back: '/view/home/doc.odt?page=1' }))`).catch(() => {});
  const bw = await page(u => u.startsWith(SERVER) && u.includes('loc=home') && u.includes('doc.odt') && u.includes('back='), 20);
  check('the office from the file\'s page: a window of its own', !!bw, (await pages()).map(x => x.url));
  if (bw) {
    const b = session(bw.webSocketDebuggerUrl);
    await b.until('window.officeTest && window.officeTest.state.ready', 300);
    await b.js("document.getElementById('close').click(); 1").catch(() => {});
    check('… closing the file closes it', await waitFor(async () => !(await pages()).some(x => x.id === bw.id), 20));
    await sleep(4000);
    check('… no office comes back', !(await pages()).some(x => x.url.includes('doc.odt') && (x.url.includes('loc=') || x.url.includes('/view/'))), (await pages()).map(x => x.url));
    b.close();
  }

  // 9. osada updated its engine: the app fetches osada's once, checks it, uses it from then on
  fs.appendFileSync('/opt/osada-desktop/resources/app/office/soffice.js', '\n// not osada\'s any longer\n');
  const id = /^([0-9a-f]{16})[0-9a-f]*\s+\*?soffice\.wasm$/m.exec(sums)[1] + '-' + /^([0-9a-f]{8})[0-9a-f]*\s+\*?soffice\.data$/m.exec(sums)[1];
  check('osada\'s engine differs from the app\'s: from osada this time', (await s.js(`window.OsadaDesktop.engine(${JSON.stringify(site)}, ${JSON.stringify(sums)})`)) === '');
  const kept = await waitFor(() => fs.existsSync(`${process.env.HOME}/.cache/osada-desktop/engine/${id}/complete`), 90);
  check('… fetched, checked and kept', kept, fs.readdirSync(`${process.env.HOME}/.cache/osada-desktop/engine`, { withFileTypes: true }).map(e => e.name));
  check('… used the next time', (await s.js(`window.OsadaDesktop.engine(${JSON.stringify(site)}, ${JSON.stringify(sums)})`)) === `osada-engine://e/${id}/`);
  await s.js(openIt({ loc: 'home', path: 'doc.odt', name: 'doc.odt', kind: 'doc', office }));
  const dw2 = await page(u => u.startsWith(SERVER) && u.includes('loc=home') && u.includes('doc.odt'), 20);
  if (dw2) {
    const d = session(dw2.webSocketDebuggerUrl);
    check('… LibreOffice shows it with that', await d.until('window.officeTest && window.officeTest.state.ready', 300) && (await d.js('window.officeTest.engine')) === `osada-engine://e/${id}/`, await d.js('window.officeTest && window.officeTest.engine').catch(e => String(e)));
    await d.js("document.getElementById('close').click(); 1").catch(() => {});
    d.close();
  } else check('… its window', false, (await pages()).map(x => x.url));

  // 10. osada in GNOME Files (GIO's WebDAV)
  await s.js('window.OsadaDesktop.settings()');
  const sw2 = await page(u => u.startsWith('osada-app://app/settings.html'), 10);
  const t2 = session(sw2.webSocketDebuggerUrl);
  const on = await t2.js('window.osadaApp.settings.files(true).then(r => r.uri, e => "error: " + e.message)');
  const uri = `dav://${NAME}@${new URL(SERVER).host}/dav/`;
  check('osada in Files: mounted', on === uri, on);
  const gio = (...a) => { try { return execFileSync('gio', a, { encoding: 'utf8', timeout: 30000, stdio: ['ignore', 'pipe', 'pipe'] }); } catch (e) { return 'error: ' + (e.stderr || e.message); } };
  const listed = gio('list', uri);
  check('… its places in Files (Home)', /^Home$/m.test(listed), listed);
  check('… a file there', gio('cat', uri + 'Home/notes.txt') === 'from the web\n', gio('cat', uri + 'Home/notes.txt'));
  fs.writeFileSync('/tmp/fromfiles.txt', 'from Files\n');
  gio('copy', '/tmp/fromfiles.txt', uri + 'Home/fromfiles.txt');
  check('… a file put there from Files is on osada', (await s.js(getText('fromfiles.txt'))).join(' ') === '200 from Files\n', await s.js(getText('fromfiles.txt')));
  check('… the bookmark in the side bar', readOr(process.env.HOME + '/.config/gtk-3.0/bookmarks').includes(uri + ' osada'), readOr(process.env.HOME + '/.config/gtk-3.0/bookmarks'));
  await t2.js('window.osadaApp.settings.files(false).then(() => 1)').catch(() => {});
  check('… off: unmounted, no bookmark', !gio('mount', '-l').includes(new URL(SERVER).host) && !readOr(process.env.HOME + '/.config/gtk-3.0/bookmarks').includes(uri), gio('mount', '-l'));
  t2.close();

  s.close();
  process.exit(fails ? 1 : 0);
})().catch(e => { console.log('FAIL ' + e); process.exit(1); });
