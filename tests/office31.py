"""Round 31: the live session and the ready-made views, in two headless Chromiums (tests/cdp.py),
run by tests/office28.sh with TEST=office31:

- two browsers with the same sheet open: each hears the other at once (who, in which tab, where);
- a save in one comes into the other within about a second (the live stream, not the 5 s look);
- after a save and a pause, the saving browser makes the file's ready-made view (a sheet's web
  page, a text's PDF), and how long LibreOffice stood still for it;
- osada's file page shows a ready-made view at once (PDF pages drawn; a sheet's cells);
- a file without one opens in the office as its view, which makes one, and "edit" is offered.

    python3 -I tests/office31.py <http://host:port> <admin name> <password> <work dir>
"""
import io
import json
import os
import sys
import time
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

cdp.BASE, NAME, PW, D = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
ROWS = int(os.environ.get("ROWS", "3000"))
ok = cdp.Check()

MANIFEST = ('<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">'
            '<manifest:file-entry manifest:full-path="/" manifest:media-type="{mt}"/>'
            '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>')
NS = ('xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
      'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:version="1.2"')


def odf(mt, body):
    z = io.BytesIO()
    with zipfile.ZipFile(z, "w", zipfile.ZIP_DEFLATED) as f:
        f.writestr(zipfile.ZipInfo("mimetype"), mt)
        f.writestr("META-INF/manifest.xml", MANIFEST.format(mt=mt))
        f.writestr("content.xml", f'<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}><office:body>{body}</office:body></office:document-content>')
    return z.getvalue()


def ods(rows):
    cells = "".join("<table:table-row>" + "".join(f'<table:table-cell office:value-type="string"><text:p>{c}</text:p></table:table-cell>' for c in r) + "</table:table-row>" for r in rows)
    return odf("application/vnd.oasis.opendocument.spreadsheet", f'<office:spreadsheet><table:table table:name="Sheet1">{cells}</table:table></office:spreadsheet>')


def odt(paras):
    return odf("application/vnd.oasis.opendocument.text", "<office:text>" + "".join(f"<text:p>{p}</text:p>" for p in paras) + "</office:text>")


PROBE = r"""
window.__probe = { ready: 0 };
setInterval(() => { if (!__probe.ready && window.officeTest && window.officeTest.state.ready) __probe.ready = Math.round(performance.now()); }, 25);
"""

# LibreOffice's thread: a heartbeat; a gap is the thread standing still (Date's times)
THREAD = r"""(() => {
  const now = () => Math.round(performance.timeOrigin + performance.now());
  globalThis.__hb = [];
  let last = now();
  setInterval(() => { const t = now(); if (t - last > 60) __hb.push([last, t - last]); last = t; }, 20);
  return 1;
})()"""


def step(*a):
    print("  ..", time.strftime("%H:%M:%S"), *a, flush=True)


def ev(b, code, secs=60):
    r = b.js(f"Promise.race([window.officeTest.ask('eval', {{code: {json.dumps(code)}}}), new Promise(r => setTimeout(() => r(null), {secs * 1000}))])")
    return r.get("value") if r and r.get("ok") else ("error: " + str(r))


def http(b, method, path, data=None, headers=None):
    import urllib.request
    import urllib.error
    ck = "; ".join(f"{c['name']}={c['value']}" for c in b.cmd("Network.getCookies", True)["cookies"])
    req = urllib.request.Request(cdp.BASE + path, data=data, method=method, headers={"cookie": ck, "x-shelf": "1", **(headers or {})})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, r.headers.get("etag"), r.read()
    except urllib.error.HTTPError as e:
        return e.code, None, e.read()


def signin(b):
    b.cmd("Page.addScriptToEvaluateOnNewDocument", True, source=PROBE)
    b.load("/signin")
    b.wait("!!document.querySelector('#si-name')", 10)
    b.focus("#si-name"); b.type(NAME); b.focus("#si-pw"); b.type(PW); b.key("Enter")
    assert b.wait("location.pathname === '/'", 10), "not signed in"
    # Round 36: these test osada's own page of a file (the office first is tests/office36.py's)
    b.js("localStorage.setItem('osada.officeFirst', 'off'), 1")


def open_office(b, path, secs=400):
    """osada's edit of the file, then its office page again with the tests' hook; seconds to ready"""
    b.load("/files/home/")
    b.wait("typeof navigate === 'function' && !!document.querySelector('.filelist, table')", 20)
    b.go(f"/edit/home/{path}")
    href = b.wait("location.pathname.startsWith('/web/') ? location.href : null", 20)
    assert href, "no office page"
    b.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    t0 = time.time()
    n0 = len(b.events)
    b.cmd("Page.navigate", True, url=href.split("#")[0] + "#test")
    ready = b.wait("window.__probe && window.__probe.ready", secs)
    if not ready or time.time() - t0 > 15:
        reqs = {}
        for m in b.events[n0:]:
            meth, pr = m.get("method", ""), m.get("params", {})
            rid = pr.get("requestId")
            if meth == "Network.requestWillBeSent":
                reqs[rid] = {"url": pr["request"]["url"].split("/")[-1][:50], "t": round(pr["timestamp"], 1), "st": "sent"}
            elif rid in reqs and meth == "Network.responseReceived":
                reqs[rid]["st"] = f"resp {pr['response']['status']} {pr['response'].get('connectionId')}"
            elif rid in reqs and meth == "Network.loadingFinished":
                reqs[rid]["st"] += " done"
            elif rid in reqs and meth == "Network.loadingFailed":
                reqs[rid]["st"] += " failed " + pr.get("errorText", "")
        print("   requests:", json.dumps([dict(r, t=round(r["t"] - min(x["t"] for x in reqs.values()), 1)) for r in reqs.values()]) if reqs else "none seen", flush=True)
    if not ready:
        b.screenshot(f"/var/tmp/r31-notready-{path.replace('.', '_')}.png")
        raise AssertionError(f"{path}: the office did not get ready: " + json.dumps([b.js("(document.getElementById('loading-text') || {}).textContent"), b.js("(document.getElementById('msg') || {}).textContent"), b.js("location.href"), b.errors[-8:]]))
    return round(time.time() - t0, 1)


def who(b):
    return b.js("JSON.parse(JSON.stringify((window.officeTest && window.officeTest.who) || []))")


def tabs_of(w):
    return [t for p in w for t in p.get("tabs", [])]


def s_live():
    """the live session: two browsers in one sheet"""
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    step("B opens small.ods:", open_office(bb, "small.ods"), "s")
    ok("A has the live stream", a.wait("window.officeTest.live.conn", 10))
    ok("B has the live stream", bb.wait("window.officeTest.live.conn", 10))
    ok("A sees both tabs at once", a.wait("(window.officeTest.who || []).reduce((n, w) => n + (w.tabs || []).length, 0) === 2", 5), json.dumps(who(a)))
    ok("the list shows in A (the same person twice)", a.js("!document.getElementById('present').hidden && document.getElementById('present-n').textContent"))
    # B goes to C7: A sees where
    ev(bb, "doc.getCurrentController().select(doc.getSheets().getByIndex(0).getCellRangeByName('C7')), 1")
    bb.js("window.officeTest.touch()")
    t0 = time.time()
    got = a.wait("(window.officeTest.who || []).some(w => (w.tabs || []).some(t => !t.here && t.place && t.place.text === 'Sheet1!C7'))", 10)
    ok("A sees B's place (Sheet1!C7)", got, json.dumps(tabs_of(who(a))))
    step(f"B's place reached A in {time.time() - t0:.1f} s")
    ok("A's own tab is marked", any(t.get("here") for t in tabs_of(who(a))))
    # B "did something" just now: what comes in waits for a pause in B's typing (5 s); past it
    time.sleep(5.5)

    # A changes a cell and saves; B takes it in at once
    for x in (a, bb):
        x.js("window.__m0 = window.officeTest.merges.length")
    ev(a, "doc.getSheets().getByIndex(0).getCellRangeByName('A1').setString('from A'), 1")
    t0 = time.time()
    ok("A saved", a.wait("!window.officeTest.state.modified && window.officeTest.log.some(l => l.includes('\"put\",200'))", 20), a.js("window.officeTest.log.slice(-5)"))
    t_put = time.time() - t0
    got = bb.wait("window.officeTest.merges.length > window.__m0", 15)
    t_in = time.time() - t0
    ok("B took A's save in", got, bb.js("window.officeTest.log.slice(-6)"))
    ok("B heard it on the live stream", bb.js("window.officeTest.log.some(l => l.includes('live saved'))"))
    ok("B has A's cell", ev(bb, "doc.getSheets().getByIndex(0).getCellRangeByName('A1').getString()") == "from A")
    step(f"A's save done after {t_put:.1f} s; in B after {t_in:.1f} s (B's look without the stream: every 5 s)")
    ok("in B within 2.5 s of A's save", t_in - t_put < 2.5, f"{t_in - t_put:.1f} s")


def s_sheetview():
    """the ready-made view: A makes it after a pause"""
    ev(a, THREAD.replace("\n", " "))
    t0 = time.time()
    etag_now = a.js("window.officeTest.state.etag")
    end = time.time() + 30
    while time.time() < end and json.loads(http(a, "GET", "/api/rendition/home/small.ods")[2]).get("parts") != ["html"]:
        time.sleep(0.5)
    ok("the sheet's view of the last save is there", json.loads(http(a, "GET", "/api/rendition/home/small.ods")[2]).get("etag") == etag_now)
    st, _, body = http(a, "GET", "/api/rendition/home/small.ods")
    info = json.loads(body)
    ok("osada keeps it for the file as it is", st == 200 and "html" in info["parts"], body[:200])
    # B only took A's save in: A makes the view of it, B none
    ok("B made no view of A's save", not bb.js(f"window.officeTest.renditions.some(r => r.etag === {json.dumps(etag_now)})"), json.dumps(bb.js("window.officeTest.renditions")))
    st, _, body = http(a, "GET", "/api/rendition/home/small.ods?part=html")
    ok("the view has A's cell", st == 200 and b"from A" in body, body[:120])


def s_textpdf():
    """a text: its PDF, and how long LibreOffice stood still for it"""
    bb.load("/files/home/")
    step("A opens t.odt:", open_office(a, "t.odt"), "s")
    ev(a, THREAD.replace("\n", " "))
    ev(a, "doc.getText().getStart().setString('Edited. '), 1")
    ok("A saved the text", a.wait("!window.officeTest.state.modified && window.officeTest.log.some(l => l.includes('\"put\",200'))", 20))
    got = a.wait("window.officeTest.renditions.find(r => r.part === 'pdf')", 30)
    ok("A made the text's PDF", got and got["status"] == 200, json.dumps(got))
    hb = ev(a, "__hb.filter(x => x[1] > 100)")
    step("text PDF:", json.dumps(got), "LibreOffice still over 100 ms:", json.dumps(hb))


def s_filepage():
    """the file page: the view at once"""
    a.load("/files/home/")
    for n in (1, 2):
        a.load("/files/home/")
        a.wait("typeof navigate === 'function'", 10)
        t0 = a.js("performance.now()")
        a.js("navigate('/view/home/t.odt')")
        got = a.wait("document.querySelector('.pdf-page canvas') ? Math.round(performance.now()) : 0", 15)
        ok(f"the file page drew the PDF's first page ({n})", got, a.text()[:200])
        if got:
            step(f"t.odt's page: first page drawn {got - t0:.0f} ms after asking ({'first time: PDF.js loaded' if n == 1 else 'again'})")
    ok("its text is there to select", a.wait("document.querySelector('.pdf-page .textLayer span') && document.querySelector('.pdf-page .textLayer').textContent.includes('quick brown fox')", 10))
    a.screenshot("/var/tmp/r31-view-odt.png")
    a.js("navigate('/view/home/small.ods')")
    # Round 32: in osada's own grid (LibreOffice's web page of it, shown here), not a frame
    got = a.wait("(document.querySelector('.sv-grid td[data-cell=\"A1\"]') || {}).textContent", 10)
    ok("the sheet's page shows its view (its cells)", got in ("a", "from A"), str(got))
    time.sleep(1)
    a.screenshot("/var/tmp/r31-view-ods.png")


def s_noview():
    """no view yet (Round 34): osada's light reader at once, LibreOffice behind the file page makes
    the view; with that off (a phone, or turned off), the office's own page on asking: as the view,
    makes one, offers edit"""
    # fresh ones: the home's own were given views behind its folder page meanwhile (Round 34)
    for nm, txt in [("nv1.odt", "a document nobody opened in the office yet"), ("nv2.odt", "another document nobody opened in the office yet")]:
        assert http(a, "PUT", f"/api/raw/home/{nm}", odt([txt]))[0] in (200, 201)
    a.load("/files/home/")
    a.wait("typeof navigate === 'function'", 10)
    a.js("localStorage.removeItem('osada.behind'); navigate('/view/home/nv1.odt')")
    ok("a file without a view: osada's light reader at once", a.wait("!!document.querySelector('.ov-lit .ov-light')", 10))
    ok("... its view made behind the page, then shown", a.wait("!!document.querySelector('.pdf-page canvas') && !document.querySelector('.ov-lit')", 120),
       json.dumps([a.text()[:300], a.errors[-5:]]))
    a.js("localStorage.setItem('osada.behind', 'off'); navigate('/view/home/nv2.odt')")
    ok("off: the light reader, the office on asking", a.wait("!!document.querySelector('.ov-light-note .ov-light-go')", 10))
    a.js("document.querySelector('.ov-light-note .ov-light-go').click()")
    href = a.wait("location.pathname.startsWith('/web/') ? location.href : null", 15)
    a.js("localStorage.removeItem('osada.behind')") if not href else None
    ok("... the office's own page as the view", href and "via=view" in href and "ro=1" in href and "w=1" in href, str(href))
    if href:
        a.cmd("Page.navigate", True, url="about:blank")
        time.sleep(0.3)
        a.cmd("Page.navigate", True, url=href.split("#")[0] + "#test")
        got = a.wait("window.__probe && window.__probe.ready", 300)
        ok("the office got ready (as the view)", got, json.dumps([a.js("(document.getElementById('loading-text') || {}).textContent"), a.js("(document.getElementById('msg') || {}).textContent"), a.errors[-5:]]))
        ok("it offers edit", a.js("!document.getElementById('edit').hidden"))
        # Round 36: "view" is osada's own page of the file (?page=1), the office being the file's page
        ok("'view' goes to osada's own page of it", a.js("document.getElementById('view').getAttribute('href').endsWith('?page=1') && !document.getElementById('view').hidden"))
        got = a.wait("window.officeTest.renditions.find(r => r.part === 'pdf')", 40)
        ok("the view made one", got and got["status"] == 200, json.dumps(got))
        # Round 34: edit there turns it into the editor in place (no page loaded again)
        a.js("window.__same = 1; document.getElementById('edit').click()")
        ok("edit: in place, the same page", a.wait("window.officeTest.readOnly === false && !!window.officeTest.editId && window.__same === 1 && !location.search.includes('ro=1')", 30))
        a.load("/files/home/")
        a.wait("typeof navigate === 'function'", 10)
        a.js("localStorage.removeItem('osada.behind'); navigate('/view/home/nv2.odt')")
        got = a.wait("!!document.querySelector('.pdf-page canvas')", 15)
        ok("next time the file page shows it", got, json.dumps([a.js("location.href"), a.text()[:300], http(a, "GET", "/api/rendition/home/nv2.odt")[2].decode()[:200], a.errors[-5:]]))


def s_bigsheet():
    """a big sheet: how long making its view stands LibreOffice still"""
    # a new version, with no view yet (Round 34: the home's folder page may have made one of the old)
    time.sleep(1.1)
    assert http(a, "PUT", "/api/raw/home/big.ods", ods([[f"r{y}c{x}" for x in range(12)] for y in range(ROWS)]))[0] in (200, 201)
    step("A opens big.ods:", open_office(a, "big.ods"), "s")
    ev(a, THREAD.replace("\n", " "))
    got = a.wait("window.officeTest.renditions.find(r => r.part === 'html')", 60)
    hb = ev(a, "__hb.filter(x => x[1] > 100)")
    ok(f"the big sheet's view ({ROWS} rows)", got and got["status"] == 200, json.dumps(got))
    step(f"big sheet view: {json.dumps(got)}; LibreOffice still over 100 ms: {json.dumps(hb)}")



def s_tabs():
    """two office tabs in one browser: one stream for both; the other takes over when the first goes"""
    first = next(t["targetId"] for t in a.cmd("Target.getTargets")["targetInfos"] if t["type"] == "page")
    t2 = a.cmd("Target.createTarget", url="about:blank")["targetId"]
    s1, s2 = a.s, a.cmd("Target.attachToTarget", targetId=t2, flatten=True)["sessionId"]
    a.s = s2
    for d in ("Page", "Network", "Runtime", "Log"):
        a.cmd(d + ".enable", True)
    a.cmd("Page.addScriptToEvaluateOnNewDocument", True, source=PROBE)
    a.s = s1
    before = a.js("(window.officeTest.who || []).filter(w => w.me).reduce((n, w) => n + w.windows, 0)")
    a.s = s2
    step("A's second tab opens small.ods:", open_office(a, "small.ods"), "s")
    c2 = a.wait("window.officeTest.live.conn", 10)
    lead2 = a.js("window.osadaLive.leading")
    a.s = s1
    c1 = a.js("window.officeTest.live.conn")
    lead1 = a.js("window.osadaLive.leading")
    ok("both tabs on one stream", c1 and c1 == c2 and lead1 and not lead2, json.dumps([c1, c2, lead1, lead2]))
    ok("the first tab sees the second", a.wait(f"(window.officeTest.who || []).some(w => w.me && w.windows === {before + 1})", 5), json.dumps(who(a)))
    # the first tab goes: the second takes the stream over
    a.cmd("Target.closeTarget", targetId=first)
    a.s = s2
    got = a.wait("window.osadaLive.leading && window.officeTest.live.conn", 15)
    ok("the second tab took the stream over", got and got != c1, json.dumps([got, c1]))
    t0 = time.time()
    got = a.wait(f"(window.officeTest.who || []).some(w => w.me && w.windows === {before})", 40)
    ok("the closed tab leaves the list (its stream went, it did not come back)", got, json.dumps(who(a)))
    step(f"the closed tab left the list after {time.time() - t0:.1f} s")
    ev(bb, "doc.getCurrentController().select(doc.getSheets().getByIndex(0).getCellRangeByName('E3')), 1")
    bb.js("window.officeTest.touch()")
    ok("events still come (B's place)", a.wait("(window.officeTest.who || []).some(w => (w.tabs || []).some(t => t.place && t.place.text === 'Sheet1!E3'))", 10), json.dumps(tabs_of(who(a))))


def s_reopen():
    """only with ONLY=reopen: the same sheet opened again and again in one browser"""
    for i in range(int(os.environ.get("TIMES", "7"))):
        try:
            step(f"open {i + 1}:", open_office(a, "small.ods", 120), "s")
            import subprocess
            ps = [l for l in subprocess.run(["ps", "-e", "-o", "rss=,vsz=,args="], capture_output=True, text=True).stdout.splitlines() if "headless_shell" in l]
            kinds = {}
            for l in ps:
                rss, vsz, args = l.split(None, 2)
                rss = f"{int(rss) // 1024}/{int(vsz) // 1048576}G"
                k = "renderer" if "--type=renderer" in args else "gpu" if "--type=gpu" in args else "utility" if "--type=utility" in args else "other"
                kinds.setdefault(k, []).append(rss)
            hist = a.cmd("Page.getNavigationHistory", True)
            step("   processes (MB):", json.dumps(kinds), "history:", len(hist["entries"]))
        except AssertionError as e:
            ok(f"open {i + 1}", False, str(e)[:400])
            break


a = cdp.Browser()
bb = cdp.Browser()
try:
    signin(a)
    ov = a.js("fetch('/api/admin/overview', {headers: {'x-shelf': '1'}}).then(r => r.json())")
    p, me = ov["placement"], ov["me"]
    coop = {"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"}
    if os.environ.get("NOSTORE"):
        coop["Cache-Control"] = "no-store"
    p["modules"]["zetaoffice"] = {"kind": "web", "title": "office", "node": me, "site": {"names": [], "under_web": True, "office": True, "content": {"kind": "static"}, "headers": coop}}
    st = a.js(f"fetch('/api/admin/placement', {{method: 'POST', headers: {{'content-type': 'application/json', 'x-shelf': '1'}}, body: {json.dumps(json.dumps(p))}}}).then(r => r.status)")
    assert st == 200, st
    files = {
        "small.ods": ods([["a", "b", "c"], ["d", "e", "f"]]),
        "t.odt": odt([f"paragraph {i}: the quick brown fox jumps over the lazy dog" for i in range(60)]),
        "new.odt": odt(["a document nobody opened in the office yet"]),
        "new2.odt": odt(["another document nobody opened in the office yet"]),
        "big.ods": ods([[f"r{y}c{x}" for x in range(12)] for y in range(ROWS)]),
    }
    for nm, data in files.items():
        print(f"uploaded {nm}: {len(data)} bytes, {http(a, 'PUT', f'/api/raw/home/{nm}', data)[0]}", flush=True)
    signin(bb)

    ONLY = [x for x in os.environ.get("ONLY", "").split(",") if x]
    for n in ['live', 'tabs', 'sheetview', 'textpdf', 'filepage', 'noview', 'bigsheet', 'reopen']:
        if (not ONLY and n != 'reopen') or n in ONLY:
            globals()['s_' + n]()
    errs = [e for e in a.errors + bb.errors if "favicon" not in e]
    print("errors:", json.dumps(errs[:15]))
finally:
    a.close()
    bb.close()
sys.exit(ok.done())
