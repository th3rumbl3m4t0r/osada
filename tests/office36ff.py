"""Round 36 in Firefox (tests/marionette.py): a spreadsheet's page is the office's own page there
(Firefox has no Document-Isolation-Policy: no LibreOffice in a frame of osada's page), osada's look
of the file at once, LibreOffice under it, edit at once, typing into it, no copy of the file made.

    python3 -I tests/office36ff.py <http://host:port> <admin name> <password> <work dir>
"""
import http.cookiejar
import io
import json
import os
import sys
import time
import urllib.request
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402  (Check)
import marionette  # noqa: E402
from office36 import ods, DIFF, SCAN  # noqa: E402  (no browser started on import: guarded)

BASE, NAME, PW, D = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
ok = cdp.Check()
jar = http.cookiejar.CookieJar()
op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))


def req(method, path, data=None, headers=None):
    r = urllib.request.Request(BASE + path, data=data, method=method, headers={'x-shelf': '1', **(headers or {})})
    try:
        with op.open(r, timeout=60) as x:
            return x.status, x.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def step(*a):
    print("  ..", time.strftime("%H:%M:%S"), *a, flush=True)


st, _ = req('POST', '/api/login', json.dumps({'username': NAME, 'password': PW}).encode(), {'content-type': 'application/json'})
assert st == 200, st
ov = json.loads(req('GET', '/api/admin/overview')[1])
p, me = ov["placement"], ov["me"]
coop = {"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"}
p["modules"]["zetaoffice"] = {"kind": "web", "title": "office", "node": me, "site": {"names": [], "under_web": True, "office": True, "content": {"kind": "static"}, "headers": coop}}
st, _ = req('POST', '/api/admin/placement', json.dumps(p).encode(), {'content-type': 'application/json'})
assert st == 200, st
st, _ = req('PUT', '/api/raw/home/ff.ods', ods([("Prices", [[("bold", "name"), ("bold", "count"), ("bold", "note")], ["apples", 12, "a long text that overflows into the next cells"], ["pears", 7, ("fill", "x")]]), ("Second", [["s2"]])]))
print("uploaded ff.ods", st, flush=True)

f = marionette.Firefox()
try:
    f.go(BASE + '/signin')
    st = f.js(f"fetch('/api/login', {{method: 'POST', headers: {{'content-type': 'application/json', 'x-shelf': '1'}}, body: JSON.stringify({{username: {json.dumps(NAME)}, password: {json.dumps(PW)}}})}}).then(r => r.status)")
    ok("signed in (Firefox)", st == 200, st)
    print("UA", f.js("navigator.userAgent"), flush=True)
    print("WEBGL", f.js("JSON.stringify((() => { const c = document.createElement('canvas'); const g = c.getContext('webgl2') || c.getContext('webgl'); return g ? [g.getParameter(g.VERSION), g.getParameter(g.RENDERER)] : null; })())"), flush=True)
    f.go(BASE + '/files/home/')
    f.wait("typeof navigate === 'function' && !!document.querySelector('.filelist, table')", 30)
    f.js("(sessionStorage.setItem('office.test', '1'), localStorage.removeItem('osada.officeFirst'), localStorage.removeItem('osada.behind'), 1)")
    t0 = time.time()
    f.js("(setTimeout(() => navigate('/view/home/ff.ods'), 0), 1)")
    got = f.wait("location.pathname.startsWith('/web/') ? location.href : ''", 15)
    ok("the spreadsheet's page: the office's own page (no frame in Firefox)", bool(got), got)
    look = f.wait("window.officeTest && window.officeTest.lookMs ? 1 : 0", 30)
    t_look = round(time.time() - t0, 2)
    ok("... osada's look of it at once", bool(look), t_look)
    time.sleep(0.3)
    look_png = f.screenshot_b64()
    ready = f.wait("window.officeTest && window.officeTest.state.ready && !document.querySelector('.office-look') ? 1 : 0", 300)
    t_ready = round(time.time() - t0, 1)
    ok("... LibreOffice in its place", bool(ready), t_ready)
    print("TIMES Firefox look", t_look, "s; LibreOffice", t_ready, "s", flush=True)
    time.sleep(1)
    lo_png = f.screenshot_b64()
    print("DOM firefox", f.js("JSON.stringify([...document.querySelectorAll('canvas, .stage > *, body > *')].map(e => { const r = e.getBoundingClientRect(); return [e.tagName, e.id || e.className || '', Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height), e.width || '', e.height || '', getComputedStyle(e).visibility, getComputedStyle(e).display]; }))"), flush=True)
    print("CANVAS firefox", f.js("JSON.stringify((() => { const c = document.getElementById('qtcanvas'); const o = { w: c.width, h: c.height, vis: getComputedStyle(c).visibility, focus: document.hasFocus(), active: document.activeElement && (document.activeElement.id || document.activeElement.tagName) }; try { const x = document.createElement('canvas'); x.width = c.width; x.height = c.height; const g = x.getContext('2d'); g.drawImage(c, 0, 0); o.px = [[60, 30], [200, 100], [5, 5], [700, 300]].map(([a, b]) => [...g.getImageData(a, b, 1, 1).data].join(',')); } catch (e) { o.err = e.message; } o.looks = document.querySelectorAll('.office-look').length; return o; })())"), flush=True)
    r = json.loads(f.js("JSON.stringify((() => { const q = document.getElementById('qtcanvas').getBoundingClientRect(); return [q.x, q.y, q.width, q.height]; })())"))
    box = [round(r[0]), round(r[1]), int(r[2]), int(r[3])]
    d = f.js(DIFF + "(" + json.dumps(look_png) + "," + json.dumps(lo_png) + "," + json.dumps(box) + ", 50, 25)")
    print("DIFF firefox sheet", json.dumps(d), flush=True)
    ok("the look as LibreOffice draws it in Firefox (under 1 % apart, as the eye sees it)", d and d["soft"] < 1, d)
    if d and d["soft"] >= 1:
        cx, cy, cw, ch = box
        lines = [["y5", cx, cy + 5, cx + 400, cy + 5], ["y30", cx, cy + 30, cx + 400, cy + 30], ["x60", cx + 60, cy, cx + 60, cy + 80], ["bot-14", cx, cy + ch - 14, cx + 300, cy + ch - 14], ["vs", cx + cw - 7, cy, cx + cw - 7, cy + ch - 1]]
        L = f.js(SCAN + "(" + json.dumps(look_png) + "," + json.dumps(lines) + ")")
        O = f.js(SCAN + "(" + json.dumps(lo_png) + "," + json.dumps(lines) + ")")
        for k in L:
            if L[k] != O[k]:
                print("LINE", k, "\n  look", json.dumps(L[k][:30]), "\n  lo  ", json.dumps(O[k][:30]), flush=True)
    ok("looking", f.js("window.officeTest.readOnly ? 1 : 0"))
    t1 = time.time()
    f.js("(document.getElementById('edit').click(), 1)")
    ok("edit: at once", f.wait("window.officeTest.readOnly === false && !!window.officeTest.editId ? 1 : 0", 30))
    print("TIMES Firefox edit", round(time.time() - t1, 2), "s", flush=True)
    # typing into it, as the keyboard does
    f.js("(document.getElementById('qtcanvas').focus(), 1)")
    f.js("window.officeTest.ask('eval', { code: \"(() => { uno('.uno:GoToCell', [['ToPoint', 'B4']]); return 1; })()\" }).then(() => 1)")
    t2 = time.time()
    keys = [{"type": "keyDown", "value": ch} for ch in "4242"] + [{"type": "keyUp", "value": "2"}]
    acts = []
    for ch in "4242":
        acts += [{"type": "keyDown", "value": ch}, {"type": "keyUp", "value": ch}]
    acts += [{"type": "keyDown", "value": ""}, {"type": "keyUp", "value": ""}]
    f.cmd('WebDriver:PerformActions', actions=[{"type": "key", "id": "kb", "actions": acts}])
    typed = f.wait("window.officeTest.ask('eval', { code: \"String(doc.getSheets().getByIndex(0).getCellRangeByName('B4').getValue())\" }).then(r => r.value === '4242' ? 1 : 0)", 20)
    ok("typing: what is typed is in the cell", bool(typed))
    print("TIMES Firefox typed", round(time.time() - t2, 2), "s", flush=True)
    f.js("window.officeTest.touch()")
    saved = False
    end = time.time() + 60
    while time.time() < end and not saved:
        st, body = req('GET', '/api/raw/home/ff.ods')
        saved = st == 200 and b'4242' in zipfile.ZipFile(io.BytesIO(body)).read('content.xml')
        time.sleep(1)
    ok("saved by itself", saved)
    time.sleep(2)
    names = [e["name"] for e in json.loads(req('GET', '/api/ls/home')[1])["entries"]]
    ok("no copy of the file next to it (base-1.ods)", not any(n.startswith("base-") or n.startswith("mine-") for n in names), names)
    f.js("(document.getElementById('close').click(), 1)")
    ok("close: the folder", f.wait("location.pathname === '/files/home/' ? 1 : 0", 30))
finally:
    f.close()
sys.exit(ok.done())
