/* osada desktop's test (Round 28), node 22 (fetch, WebSocket): drives the app over DevTools
   (--remote-debugging-port=9222, OSADA_DESKTOP_TEST=1) with a file on this computer open in it:
   LibreOffice shows it, a change made in it is saved to the file by itself, a change made to the
   file on disk comes in, the start page is there.

     node test_desktop.js <the file> <a word in it>
*/
'use strict';
const fs = require('fs');
const { execFileSync } = require('child_process');
const [file, word] = process.argv.slice(2);
let fails = 0;
const check = (name, ok, extra) => { console.log((ok ? 'ok   ' : 'FAIL ') + name + (ok || extra === undefined ? '' : '  -- ' + JSON.stringify(extra).slice(0, 400))); if (!ok) fails++; };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const text = () => execFileSync('python3', ['-c', 'import sys,zipfile,re; print(re.sub(r"<[^>]+>", "", zipfile.ZipFile(sys.argv[1]).read("content.xml").decode()))', file]).toString();

async function page(match, secs) {
  for (let i = 0; i < secs; i++) {
    try {
      const l = await (await fetch('http://127.0.0.1:9222/json')).json();
      const p = l.find(x => x.type === 'page' && x.url.startsWith(match));
      if (p) return p;
    } catch (e) { /* not yet */ }
    await sleep(1000);
  }
  return null;
}
function session(url) {
  const ws = new WebSocket(url);
  let n = 0;
  const wait = new Map();
  ws.onmessage = m => { const d = JSON.parse(m.data); if (d.id && wait.has(d.id)) { wait.get(d.id)(d); wait.delete(d.id); } };
  const opened = new Promise((r, j) => { ws.onopen = r; ws.onerror = () => j(new Error('no DevTools connection')); setTimeout(() => j(new Error('no DevTools connection (timeout)')), 15000); });
  const js = async expr => {
    await opened;
    const id = ++n;
    const r = await new Promise((res, rej) => { wait.set(id, res); setTimeout(() => rej(new Error('no answer')), 60000); ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression: expr, awaitPromise: true, returnByValue: true } })); });
    return r.result && r.result.result ? r.result.result.value : undefined;
  };
  const until = async (expr, secs) => { for (let i = 0; i < secs * 4; i++) { try { const v = await js(expr); if (v) return v; } catch (e) { /* not yet */ } await sleep(250); } return false; };
  return { js, until, close: () => ws.close() };
}
const ev = code => `window.officeTest.ask('eval', {code: ${JSON.stringify(code)}}).then(r => r.value)`;

(async () => {
  const p = await page('osada-app://office/', 60);
  check('the office window', !!p, p);
  if (!p) process.exit(1);
  const s = session(p.webSocketDebuggerUrl);
  const ready = await s.until('window.officeTest && window.officeTest.state.ready', 240);
  check('LibreOffice shows the file', ready, await s.js("document.getElementById('loading-text').textContent"));
  check('cross-origin isolated (its threads)', await s.js('window.crossOriginIsolated'));
  check('the file in it', String(await s.js(ev('doc.getText().getString()'))).includes(word), await s.js(ev('doc.getText().getString()')));
  check('osada\'s header, no view nor share for a local file', await s.js("document.getElementById('view').hidden && document.getElementById('share').hidden && !document.getElementById('saves').hidden"));
  await s.js(ev("(() => { const t = doc.getText(); let f = null; for (const p of t.createEnumeration()) { f = p; break; } t.insertTextPortion('Desktop ', [], f.getStart()); return 1; })()"));
  let saved = false;
  for (let i = 0; i < 40 && !saved; i++) { await sleep(1000); try { saved = text().includes('Desktop ' + word); } catch (e) { /* being written */ } }
  check('saved to the file by itself', saved, text());
  // the file changed on disk meanwhile (another program, a sync): it comes in
  execFileSync('python3', ['-c', `
import sys, zipfile, io
f = sys.argv[1]; z = zipfile.ZipFile(f); out = io.BytesIO()
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as w:
    for i in z.infolist():
        d = z.read(i.filename)
        if i.filename == "content.xml": d = d.decode().replace("tail", "tail from disk", 1).encode()
        w.writestr(i, d, zipfile.ZIP_STORED if i.filename == "mimetype" else zipfile.ZIP_DEFLATED)
open(f, "wb").write(out.getvalue())`, file]);
  const came = await s.until(ev("doc.getText().getString().includes('tail from disk') && doc.getText().getString().startsWith('Desktop')"), 40);
  check('a change made on disk comes in, in place', came, await s.js(ev('doc.getText().getString()')));
  // the bundled engine: Basic there (ZetaOffice's has none): a module in the document, a function run
  if (process.env.EXPECT_BASIC === '1') {
    const basic = await s.js(ev("(() => { const libs = doc.BasicLibraries; if (!libs.hasByName('Standard')) libs.createLibrary('Standard'); const lib = libs.getByName('Standard'); lib.insertByName('Probe', 'Function Twice(n)\\n  Twice = \"basic \" & (n * 2)\\nEnd Function\\n'); return String(doc.getScriptProvider().getScript('vnd.sun.star.script:Standard.Probe.Twice?language=Basic&location=document').invoke([21], {}, {})); })()"));
    check('Basic in the bundled engine', basic === 'basic 42', basic);
  }
  s.close();
  process.exit(fails ? 1 : 0);
})();
