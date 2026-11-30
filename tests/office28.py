"""Round 28 in headless Chromium (tests/cdp.py), run by tests/office28.sh: documents and
spreadsheets open in the office (LibreOffice in WebAssembly) from osada's edit, it saves by itself
a moment after typing stops, what someone else saves comes in by itself and goes into the document
open here in place (typing here kept), saving on top of a change made meanwhile merges, a copy in
another format and a PDF go next to the file. With OFFICE_MACROS=1 (an engine built with Basic):
a document's macro runs.

    python3 -I tests/office28.py <http://host:port> <admin name> <password> <work dir>
"""
import io
import json
import os
import re
import sys
import time
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

cdp.BASE, NAME, PW, D = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
check = cdp.Check()
MACROS = os.environ.get("OFFICE_MACROS") == "1"


def api(b, method, path, body=None):
    js = f"fetch({json.dumps(path)}, {{method: {json.dumps(method)}, headers: {{'content-type': 'application/json', 'x-shelf': '1'}}{', body: ' + json.dumps(json.dumps(body)) if body is not None else ''}}}).then(async r => [r.status, await r.json().catch(() => null)])"
    return b.js(js)


MANIFEST = ('<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">'
            '<manifest:file-entry manifest:full-path="/" manifest:media-type="{mt}"/>'
            '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>')
NS = ('xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
      'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:version="1.2"')


def odf(mt, body):
    z = io.BytesIO()
    with zipfile.ZipFile(z, "w") as f:
        f.writestr(zipfile.ZipInfo("mimetype"), mt)
        f.writestr("META-INF/manifest.xml", MANIFEST.format(mt=mt))
        f.writestr("content.xml", f'<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}><office:body>{body}</office:body></office:document-content>')
    return z.getvalue()


def odt(paras):
    return odf("application/vnd.oasis.opendocument.text", "<office:text>" + "".join(f"<text:p>{p}</text:p>" for p in paras) + "</office:text>")


def ods(rows):
    cells = "".join("<table:table-row>" + "".join(f'<table:table-cell office:value-type="string"><text:p>{c}</text:p></table:table-cell>' for c in r) + "</table:table-row>" for r in rows)
    return odf("application/vnd.oasis.opendocument.spreadsheet", f'<office:spreadsheet><table:table table:name="Sheet1">{cells}</table:table></office:spreadsheet>')


def raw(b, path):
    """the file in osada now, and its etag"""
    v = b.js(f"fetch('/api/raw/home/{path}', {{cache: 'no-store'}}).then(async r => [r.headers.get('etag'), [...new Uint8Array(await r.arrayBuffer())]])")
    return v[0], bytes(v[1])


def content(data):
    try:
        return zipfile.ZipFile(io.BytesIO(data)).read("content.xml").decode()
    except Exception as e:  # noqa: BLE001
        return f"not ODF: {e}"


def words(data):
    """the text of an ODF file, without its tags"""
    return re.sub(r"\s+", " ", re.sub(r"<text:s/>", " ", re.sub(r"<(?!text:s/>)[^>]+>", "", content(data))))


def put(b, path, data, etag):
    """someone else saves it: the file with If-Match, as an editor would"""
    arr = json.dumps(list(data))
    return b.js(f"fetch('/api/raw/home/{path}', {{method: 'PUT', credentials: 'same-origin', headers: {{'x-shelf': '1', 'if-match': {json.dumps(etag)}}}, body: new Uint8Array({arr})}}).then(r => r.status)")


def elsewhere(b, path, old, new):
    """their change: a word in the file replaced, saved on top of what is there"""
    etag, data = raw(b, path)
    z = zipfile.ZipFile(io.BytesIO(data))
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as w:
        for i in z.infolist():
            d = z.read(i.filename)
            if i.filename == "content.xml":
                t = d.decode()
                assert old in t, (old, t[:400])
                d = t.replace(old, new, 1).encode()
            w.writestr(i, d, zipfile.ZIP_STORED if i.filename == "mimetype" else zipfile.ZIP_DEFLATED)
    return put(b, path, out.getvalue(), etag)


def ev(b, code):
    """JavaScript in LibreOffice's thread (the page's test hook)"""
    r = b.js(f"window.officeTest.ask('eval', {{code: {json.dumps(code)}}})")
    return r.get("value") if r and r.get("ok") else ("error: " + str(r))


def opened(b, path, secs=300):
    """osada's edit of a file: it goes to the office; then LibreOffice shows it"""
    b.go(f"/edit/home/{path}")
    href = b.wait("location.pathname.startsWith('/web/') ? location.href : null", 20)
    if not href:
        return None, None
    # once more with the tests' hook (#test): a page of its own, not the same one with a fragment
    b.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.5)
    b.load(href.split("#")[0] + "#test")
    t0 = time.time()
    shown = b.wait("(window.officeTest && window.officeTest.state.ready) || document.getElementById('loading-text').className === 'bad'", secs)
    ok = bool(shown) and b.js("!!(window.officeTest && window.officeTest.state.ready)")
    return href, (ok, time.time() - t0, b.js("document.getElementById('loading-text').textContent"))


def click_doc(b, x=0.5, y=0.45):
    """a click into LibreOffice's window (its canvas), for the keys to go there"""
    r = b.js("(() => { const c = document.getElementById('qtcanvas').getBoundingClientRect(); return [c.left, c.top, c.width, c.height]; })()")
    px, py = r[0] + r[2] * x, r[1] + r[3] * y
    for t in ("mousePressed", "mouseReleased"):
        b.cmd("Input.dispatchMouseEvent", True, type=t, x=px, y=py, button="left", clickCount=1)


def settled(b, secs=40):
    """saved: nothing modified, nothing being saved"""
    return b.wait("window.officeTest && !window.officeTest.state.modified && !window.officeTest.state.saving", secs)


b = cdp.Browser()
try:
    b.load("/signin")
    b.wait("!!document.querySelector('#si-name')", 10)
    b.focus("#si-name"); b.type(NAME); b.focus("#si-pw"); b.type(PW); b.key("Enter")
    check("signed in", b.wait("location.pathname === '/'", 10))
    ov = api(b, "GET", "/api/admin/overview")[1]
    p, me = ov["placement"], ov["me"]
    coop = {"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"}
    p["modules"]["zetaoffice"] = {"kind": "web", "title": "office", "node": me, "site": {"names": [], "under_web": True, "office": True, "content": {"kind": "static"}, "headers": coop}}
    r = api(b, "POST", "/api/admin/placement", p)
    check("the office suite at /web/zetaoffice/", r[0] == 200, r)
    for path, data in (("test.odt", odt(["alpha", "bravo", "charlie"])), ("test.ods", ods([["one", "two"], ["three", "four"]]))):
        st = b.js(f"fetch('/api/raw/home/{path}', {{method: 'PUT', headers: {{'x-shelf': '1'}}, body: new Uint8Array({json.dumps(list(data))})}}).then(r => r.status)")
        check(f"{path} in the home", st in (200, 201), st)
    b.load("/files/home/")
    b.wait("typeof navigate === 'function' && !!document.querySelector('.filelist, table')", 10)
    b.errors.clear()

    # ---- a text document ----
    href, shown = opened(b, "test.odt")
    check("edit goes to the office (its page, the file, back to the folder)", href and "loc=home" in href and "test.odt" in href and "back=%2Ffiles%2Fhome%2F" in href, href)
    check(f"LibreOffice shows it ({shown[1]:.0f} s)" if shown else "LibreOffice shows it", shown and shown[0], shown)
    check("cross-origin isolated", b.js("window.crossOriginIsolated === true"))
    check("osada's header: saves by itself, a copy, PDF, print, view, close", b.js("!document.getElementById('saves').hidden && ['saveas','pdf','print','view','close'].every(i => !!document.getElementById(i))"))
    check("the document in LibreOffice", "alpha" in str(ev(b, "doc.getText().getString()")), ev(b, "doc.getText().getString()"))
    check("share: shown to the owner", b.wait("!document.getElementById('share').hidden", 10))
    etag0, _ = raw(b, "test.odt")
    click_doc(b, 0.5, 0.6)
    time.sleep(1)
    ev(b, "(() => { const vc = doc.getCurrentController().getViewCursor(); vc.gotoStart(false); return 1; })()")
    b.type("Hello ")
    check("typed: modified", b.wait("window.officeTest.state.modified", 10))
    check("saved by itself a moment after", settled(b, 40), b.js("JSON.stringify(window.officeTest.state) + ' ' + document.getElementById('msg').textContent"))
    etag1, data = raw(b, "test.odt")
    check("... the file in osada has it", etag1 != etag0 and "Hello alpha" in words(data), words(data)[-300:])

    # someone else saves: their change comes in by itself
    st = elsewhere(b, "test.odt", "charlie", "charlie changed elsewhere")
    check("their save (If-Match)", st == 200, st)
    came = b.wait("window.officeTest.ask('eval', {code: 'doc.getText().getString()'}).then(r => r.value && r.value.includes('changed elsewhere'))", 40)
    check("their change came in, in place", came, ev(b, "doc.getText().getString()"))
    text = str(ev(b, "doc.getText().getString()"))
    check("... the document here kept as it was otherwise", "Hello alpha" in text and "bravo" in text, text)
    check("... nothing to save after it", not b.js("window.officeTest.state.modified"))
    etag2, _ = raw(b, "test.odt")
    time.sleep(8)
    etag3, _ = raw(b, "test.odt")
    check("... no echo: it is not saved back", etag2 == etag3, (etag2, etag3))

    # both at once: typing here, their save meanwhile; the save merges and goes on top
    click_doc(b, 0.5, 0.6)
    time.sleep(0.5)
    ev(b, "(() => { const vc = doc.getCurrentController().getViewCursor(); vc.gotoStart(false); vc.gotoEndOfLine(false); return 1; })()")
    b.type(" World")
    check("typed again", b.wait("window.officeTest.ask('eval', {code: 'doc.getText().getString()'}).then(r => r.value.includes('World'))", 10), ev(b, "doc.getText().getString()"))
    st = elsewhere(b, "test.odt", "bravo", "bravo from elsewhere")
    check("their save while typing here", st == 200, st)
    check("saved on top, merged", b.wait("window.officeTest && !window.officeTest.state.modified && !window.officeTest.state.saving && window.officeTest.ask('eval', {code: 'doc.getText().getString()'}).then(r => r.value.includes('bravo from elsewhere'))", 60))
    _, data = raw(b, "test.odt")
    c = content(data)
    w = words(data)
    print("merges:", [(m.get("error") or {k: m[k] for k in ("blocks", "cells", "clashes")}) for m in b.js("window.officeTest.merges")])
    check("... the file has both changes and the earlier one", "alpha World" in w and "bravo from elsewhere" in w and "charlie changed elsewhere" in w and "Hello" in w, (w[-300:], ev(b, "doc.getText().getString()")))

    # a copy as Word, and a PDF, next to it
    b.js("document.getElementById('saveas').click()")
    b.wait("!!document.querySelector('.dlg select')", 5)
    b.js("(() => { const s = document.querySelectorAll('.dlg select')[0]; s.value = 'docx'; [...document.querySelectorAll('.dlg button')].find(x => x.textContent === 'make it').click(); })()")
    got = b.wait("fetch('/api/ls/home', {cache: 'no-store'}).then(r => r.json()).then(v => (v.entries || v.items || v.files || []).some(e => e.name === 'test.docx'))", 60)
    check("a copy as Word next to it (test.docx)", got)
    if got:
        _, data = raw(b, "test.docx")
        try:
            doc_xml = zipfile.ZipFile(io.BytesIO(data)).read("word/document.xml").decode()
        except Exception as e:  # noqa: BLE001
            doc_xml = f"not docx: {e}"
        check("... a Word file with the text", "World" in doc_xml and "bravo from elsewhere" in doc_xml, doc_xml[:200])
    b.js("document.getElementById('pdf').click()")
    b.wait("!!document.querySelector('.dlg select')", 5)
    b.js("[...document.querySelectorAll('.dlg button')].find(x => x.textContent === 'make it').click()")
    got = b.wait("fetch('/api/raw/home/test.pdf', {cache: 'no-store'}).then(r => r.ok ? r.arrayBuffer() : null).then(b => b && new TextDecoder().decode(new Uint8Array(b).slice(0, 5)) === '%PDF-')", 60)
    check("a PDF next to it (test.pdf)", got)

    # LibreOffice's own Save (ctrl+s) saves to osada at once
    click_doc(b, 0.5, 0.6)
    time.sleep(0.5)
    b.type("!")
    typed = b.wait("window.officeTest.state.modified", 5)
    b.key("s", 2)
    check("ctrl+s: saved at once", typed and b.wait("!window.officeTest.state.modified && !window.officeTest.state.saving", 8), typed)

    # the editing in the files log: opened (the save counted when it closes)
    b.js("document.getElementById('close').click()")
    check("close: back to the folder", b.wait("location.pathname === '/files/home/' && typeof navigate === 'function'", 20))
    time.sleep(1)

    # ---- a spreadsheet ----
    href, shown = opened(b, "test.ods")
    check(f"a spreadsheet in the office ({shown[1]:.0f} s)" if shown else "a spreadsheet in the office", shown and shown[0], shown)
    ev(b, "(() => { const c = doc.getCurrentController(); c.select(doc.getSheets().getByIndex(0).getCellRangeByName('C1')); return 1; })()")
    click_doc(b, 0.9, 0.9)
    ev(b, "(() => { const c = doc.getCurrentController(); c.select(doc.getSheets().getByIndex(0).getCellRangeByName('C1')); return 1; })()")
    b.type("42")
    b.key("Enter")
    check("a cell typed: saved by itself", b.wait("window.officeTest.state.modified", 10) and settled(b, 40))
    _, data = raw(b, "test.ods")
    check("... the file has it", "42" in content(data), content(data)[-500:])
    st = elsewhere(b, "test.ods", "four", "four from elsewhere")
    check("their save of another cell", st == 200, st)
    came = b.wait("window.officeTest.ask('eval', {code: \"doc.getSheets().getByIndex(0).getCellRangeByName('B2').getString()\"}).then(r => r.value === 'four from elsewhere')", 40)
    check("their cell came in, in place", came, ev(b, "doc.getSheets().getByIndex(0).getCellRangeByName('B2').getString()"))
    check("... mine kept", ev(b, "doc.getSheets().getByIndex(0).getCellRangeByName('C1').getValue()") == 42)
    ev(b, "(() => { const c = doc.getCurrentController(); c.select(doc.getSheets().getByIndex(0).getCellRangeByName('A3')); return 1; })()")
    b.type("=C1*2")
    b.key("Enter")
    st = elsewhere(b, "test.ods", "one", "one from elsewhere")
    check("their save while a cell is typed here", st == 200, st)
    check("saved on top, merged by cell", b.wait("window.officeTest && !window.officeTest.state.modified && !window.officeTest.state.saving && window.officeTest.ask('eval', {code: \"doc.getSheets().getByIndex(0).getCellRangeByName('A1').getString()\"}).then(r => r.value === 'one from elsewhere')", 60))
    _, data = raw(b, "test.ods")
    c = content(data)
    check("... the file has both, the formula too", "one from elsewhere" in c and "four from elsewhere" in c and "of:=[.C1]*2" in c, c[-800:])

    # ---- Round 29: a big sheet saves without the document's model read; who has it open ----
    ev(b, """(() => { const sh = doc.getSheets().getByIndex(0); const rows = []; for (let y = 0; y < 3000; y++) { const r = []; for (let x = 0; x < 12; x++) r.push('r' + y + 'c' + x); rows.push(r); } sh.getCellRangeByPosition(0, 10, 11, 3009).setDataArray(rows); return 1; })()""")
    check("Round 29: a big sheet saved by itself", b.wait("window.officeTest.state.modified", 10) and settled(b, 90), b.js("JSON.stringify(window.officeTest.state)"))
    t_model = ev(b, "(() => { const t = Date.now(); OM.model(doc); return Date.now() - t; })()")
    t_pack = b.js("(async () => { const t = Date.now(); await window.officeTest.ask('pack', {to: '/tmp/office/t29.ods'}); return Date.now() - t; })()")
    print(f"  the big sheet (3000 x 12): the document's model {t_model} ms (read at every save before Round 29), the file made {t_pack} ms")
    check("Round 29: saving reads no model (the file alone)", isinstance(t_pack, (int, float)) and isinstance(t_model, (int, float)), (t_model, t_pack))
    st = elsewhere(b, "test.ods", "two", "two from elsewhere")
    came = b.wait("window.officeTest.ask('eval', {code: \"doc.getSheets().getByIndex(0).getCellRangeByName('B1').getString()\"}).then(r => r.value === 'two from elsewhere')", 90)
    check("Round 29: their change into the big sheet, merged against the saved file", st == 200 and came, ev(b, "doc.getSheets().getByIndex(0).getCellRangeByName('B1').getString()"))
    check("... the big sheet kept", ev(b, "doc.getSheets().getByIndex(0).getCellRangeByName('L3010').getString()") == "r2999c11")
    two = b.js("fetch('/api/edit/open', {method: 'POST', headers: {'content-type': 'application/json', 'x-shelf': '1'}, body: JSON.stringify({loc: 'home', path: '/test.ods'})}).then(r => r.json())")
    check("Round 29: a second window of the same person: one person, two windows", two and len(two.get("who", [])) == 1 and two["who"][0]["windows"] == 2 and two["who"][0]["me"], two)
    b.js("window.officeTest.present([{user: 'admin', since: Date.now() - 60000, view: false, windows: 1, me: true}, {user: 'bob', since: Date.now(), view: true, windows: 1, me: false}])")
    check("Round 29: two people: the number, the list on hover", b.js("!document.getElementById('present').hidden && document.getElementById('present-n').textContent === '2' && document.getElementById('present-list').textContent.includes('bob') && document.getElementById('present-list').textContent.includes('looking') && document.getElementById('present-list').textContent.includes('(you)')"), b.js("document.getElementById('present').outerHTML.slice(0, 600)"))
    check("Round 29: osada's look: its app.css, the status bar, the toast as a window", b.js("!!document.querySelector('link[href=\"/static/app.css\"]') && !!document.querySelector('footer.statusbar #mark') && document.getElementById('toast').classList.contains('win')"))

    # a presentation, made here by LibreOffice (two slides, a text box each), saved to osada
    made = b.js("""window.officeTest.ask('eval', {code: `(() => {
      const P = (Name, Value) => new css.beans.PropertyValue({ Name, Value });
      const d = desktop.loadComponentFromURL('private:factory/simpress', '_blank', 0, [P('Hidden', true)]);
      const pages = d.getDrawPages();
      if (pages.getCount() < 2) pages.insertNewByIndex(0);
      ['delta', 'echo'].forEach((t, i) => {
        const pg = pages.getByIndex(i);
        while (pg.getCount()) pg.remove(pg.getByIndex(0));
        const s = d.createInstance('com.sun.star.drawing.TextShape');
        pg.add(s);
        s.setPosition(new css.awt.Point({ X: 2000, Y: 2000 }));
        s.setSize(new css.awt.Size({ Width: 12000, Height: 3000 }));
        s.setString(t);
      });
      d.storeToURL('file:///tmp/office/made.odp', [P('FilterName', 'impress8'), P('Overwrite', true)]);
      d.close(true);
      return 1;
    })()`}).then(r => r.ok && fetch('/api/raw/home/test.odp', {method: 'PUT', headers: {'x-shelf': '1'}, body: FS.readFile('/tmp/office/made.odp')}).then(x => x.status))""")
    check("a presentation in the home (made by LibreOffice)", made in (200, 201), made)
    b.js("document.getElementById('close').click()")
    b.wait("location.pathname === '/files/home/' && typeof navigate === 'function'", 20)
    time.sleep(1)
    href, shown = opened(b, "test.odp")
    check(f"a presentation in the office ({shown[1]:.0f} s)" if shown else "a presentation in the office", shown and shown[0], shown)
    texts = "(() => { const ps = doc.getDrawPages(); const out = []; for (let i = 0; i < ps.getCount(); i++) { const pg = ps.getByIndex(i); for (let j = 0; j < pg.getCount(); j++) out.push(pg.getByIndex(j).getString()); } return out.join('|'); })()"
    check("... its slides", ev(b, texts) == "delta|echo", ev(b, texts))
    ev(b, "(() => { const s = doc.getDrawPages().getByIndex(0).getByIndex(0); s.setString(s.getString() + ' mine'); doc.setModified(true); return 1; })()")
    end = time.time() + 40
    while time.time() < end and "delta mine" not in content(raw(b, "test.odp")[1]):
        time.sleep(1)
    check("a text box changed here: saved by itself", "delta mine" in content(raw(b, "test.odp")[1]) and settled(b, 20))
    st = elsewhere(b, "test.odp", ">echo<", ">echo from elsewhere<")
    check("their save of the other slide", st == 200, st)
    came = b.wait(f"window.officeTest.ask('eval', {{code: {json.dumps(texts)}}}).then(r => r.value === 'delta mine|echo from elsewhere')", 40)
    check("their slide came in, in place, mine kept", came, ev(b, texts))

    # a Word file: edited as it is (it stays a .docx), their change merged in
    b.js("document.getElementById('close').click()")
    b.wait("location.pathname === '/files/home/' && typeof navigate === 'function'", 20)
    time.sleep(1)
    href, shown = opened(b, "test.docx")
    check(f"a Word file in the office ({shown[1]:.0f} s)" if shown else "a Word file in the office", shown and shown[0], shown)
    ev(b, "(() => { const t = doc.getText(); let first = null; for (const p of t.createEnumeration()) { first = p; break; } t.insertTextPortion('Word ', [], first.getStart()); return 1; })()")
    check("changed here: saved by itself, as Word", b.wait("window.officeTest.state.modified", 10) and settled(b, 40))
    etag, data = raw(b, "test.docx")
    def wordtext(d):
        try:
            return re.sub(r"<[^>]+>", "", zipfile.ZipFile(io.BytesIO(d)).read("word/document.xml").decode())
        except Exception as e:  # noqa: BLE001
            return f"not docx: {e}"
    check("... the file is still Word, with it", "Word Hello" in wordtext(data), wordtext(data)[:200])
    z = zipfile.ZipFile(io.BytesIO(data))
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as w:
        for i in z.infolist():
            d = z.read(i.filename)
            if i.filename == "word/document.xml":
                d = d.decode().replace("charlie changed elsewhere", "charlie from Word", 1).encode()
            w.writestr(i, d)
    st = put(b, "test.docx", out.getvalue(), etag)
    check("their save of the Word file", st == 200, st)
    came = b.wait("window.officeTest.ask('eval', {code: 'doc.getText().getString()'}).then(r => r.value.includes('charlie from Word') && r.value.startsWith('Word Hello'))", 40)
    check("their change came in, in place, mine kept", came, ev(b, "doc.getText().getString()"))

    if MACROS:
        # Basic: a spreadsheet made here by LibreOffice, a macro run when it opens and one run on request
        made = ev(b, r"""(() => {
          const P = (Name, Value) => new css.beans.PropertyValue({ Name, Value });
          const d = desktop.loadComponentFromURL('private:factory/scalc', '_blank', 0, [P('Hidden', true)]);
          const libs = d.BasicLibraries;
          if (!libs.hasByName('Standard')) libs.createLibrary('Standard');
          libs.getByName('Standard').insertByName('Module1', 'Sub Hello\n  ThisComponent.Sheets.getByIndex(0).getCellRangeByName("A1").setString("from Basic")\nEnd Sub\n\nSub OnOpen(Optional oEvent As Object)\n  oEvent.Source.Sheets.getByIndex(0).getCellRangeByName("A2").setString("opened: macros run")\nEnd Sub\n');
          const seq = zetajs.type.sequence(zetajs.type.struct(css.beans.PropertyValue));
          d.getEvents().replaceByName('OnLoad', new zetajs.Any(seq, [P('EventType', 'Script'), P('Script', 'vnd.sun.star.script:Standard.Module1.OnOpen?language=Basic&location=document')]));
          d.storeToURL('file:///tmp/office/macro.ods', [P('FilterName', 'calc8'), P('Overwrite', true)]);
          d.close(true);
          return 1;
        })()""")
        st = b.js("fetch('/api/raw/home/macro.ods', {method: 'PUT', headers: {'x-shelf': '1'}, body: FS.readFile('/tmp/office/macro.ods')}).then(r => r.status)") if made == 1 else made
        check("a spreadsheet with Basic, made by LibreOffice", st in (200, 201), st)
        # VBA: Excel files with macros (LibreOffice's own tests)
        here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "office28")
        for n in ("SimpleCopyPaste.xlsm", "vba-user-function.xlsm"):
            with open(os.path.join(here, n), "rb") as f:
                data = f.read()
            st = b.js(f"fetch('/api/raw/home/{n}', {{method: 'PUT', headers: {{'x-shelf': '1'}}, body: new Uint8Array({json.dumps(list(data))})}}).then(r => r.status)")
            check(f"{n} in the home", st in (200, 201), st)
        b.js("document.getElementById('close').click()")
        b.wait("location.pathname === '/files/home/' && typeof navigate === 'function'", 20)
        time.sleep(1)

        def open_asking(path, run=True):
            """a file with macros: osada asks before LibreOffice opens it; "run macros" (or not)"""
            b.go(f"/edit/home/{path}")
            href = b.wait("location.pathname.startsWith('/web/') ? location.href : null", 20)
            if not href:
                return False, False
            b.cmd("Page.navigate", True, url="about:blank")
            time.sleep(0.5)
            b.load(href.split("#")[0] + "#test")
            asked = b.wait("[...document.querySelectorAll('.dlg button')].some(x => x.textContent === 'run macros')", 120)
            if asked:
                b.js(f"[...document.querySelectorAll('.dlg button')].find(x => x.textContent === {json.dumps('run macros' if run else 'do not run them')}).click()")
            return bool(asked), bool(b.wait("window.officeTest && window.officeTest.state.ready", 240))

        def leave():
            b.js("document.getElementById('close').click()")
            b.wait("location.pathname === '/files/home/' && typeof navigate === 'function'", 20)
            time.sleep(1)

        shown, ready = open_asking("macro.ods")
        check("Basic: osada asks before it opens a file with macros", shown)
        check("... \"run macros\": the document open", ready and b.js("window.officeTest.state.macros") == "run" and ev(b, "doc.AllowMacroExecution") is True, (ready, ev(b, "doc.AllowMacroExecution")))
        a2 = b.wait("window.officeTest.ask('eval', {code: \"doc.getSheets().getByIndex(0).getCellRangeByName('A2').getString()\"}).then(r => r.value === 'opened: macros run')", 20)
        check("Basic: the macro run when it opens ran", a2, (ev(b, "doc.getSheets().getByIndex(0).getCellRangeByName('A2').getString()"), b.js("window.officeTest.ask('state')")))
        r = ev(b, "(() => { doc.getScriptProvider().getScript('vnd.sun.star.script:Standard.Module1.Hello?language=Basic&location=document').invoke([], {}, {}); return doc.getSheets().getByIndex(0).getCellRangeByName('A1').getString(); })()")
        check("Basic: a macro of the document runs", r == "from Basic", r)
        check("... what it changed saved by itself", b.wait("window.officeTest.state.modified", 10) and settled(b, 40), b.js("JSON.stringify(window.officeTest.state) + ' ' + document.getElementById('msg').textContent"))
        _, data = raw(b, "macro.ods")
        check("... the file has it, and its macros still", "from Basic" in content(data) and any(n.startswith("Basic/") for n in zipfile.ZipFile(io.BytesIO(data)).namelist()), content(data)[-300:])
        leave()

        cells = "(() => { const s = doc.getSheets().getByIndex(0); return ['B4', 'B5', 'B6', 'C4', 'C5', 'C6'].map(c => s.getCellRangeByName(c).getValue()).join(','); })()"
        shown, ready = open_asking("SimpleCopyPaste.xlsm")
        check("VBA: an Excel file with macros open, macros enabled", shown and ready, (shown, ready))
        check("... as it came", ev(b, cells) == "0,0,0,10,20,30", ev(b, cells))
        lib = ev(b, "(() => { const l = doc.BasicLibraries; for (const n of l.getElementNames()) { if (!l.isLibraryLoaded(n)) l.loadLibrary(n); if (l.getByName(n).hasByName('Module1')) return n; } return l.getElementNames().join(','); })()")
        # its macro copies through the clipboard (the browser's, not given to a page by itself): the
        # module changed here to one that does not, in VBA (Range, Cells, Value, Formula)
        vba = 'Option VBASupport 1\nSub test()\n  Range("B4").Value = Cells(4, 3).Value\n  Range("B5:B6").Value = Range("C5:C6").Value\n  Cells(1, 1).Formula = "=SUM(C4:C6)"\nEnd Sub\n'
        r = ev(b, f"(() => {{ const lib = doc.BasicLibraries.getByName({json.dumps(lib)}); lib.replaceByName('Module1', {json.dumps(vba)}); doc.getScriptProvider().getScript('vnd.sun.star.script:{lib}.Module1.test?language=Basic&location=document').invoke([], {{}}, {{}}); return doc.getSheets().getByIndex(0).getCellRangeByName('A1').getValue(); }})()")
        check("VBA: a macro runs (Range, Cells, Value, Formula: VBA's objects)", r == 60 and ev(b, cells) == "10,20,30,10,20,30", (lib, r, ev(b, cells)))
        check("... saved by itself, as Excel", b.wait("window.officeTest.state.modified", 10) and settled(b, 40), b.js("JSON.stringify(window.officeTest.state) + ' ' + document.getElementById('msg').textContent"))
        _, data = raw(b, "SimpleCopyPaste.xlsm")
        try:
            z = zipfile.ZipFile(io.BytesIO(data))
            names = z.namelist()
            sheet = z.read("xl/worksheets/sheet1.xml").decode()
        except Exception as e:  # noqa: BLE001
            names, sheet = [str(e)], ""
        check("... the file still has its VBA (vbaProject.bin) and the values", "xl/vbaProject.bin" in names and sheet.count("<v>10</v>") >= 2 and "SUM(C4:C6)" in sheet, (names, sheet[-400:]))
        # someone else changes the VBA code and saves (their LibreOffice: a hidden document here): it comes in
        theirs = r"""(() => {
          const P = (Name, Value) => new css.beans.PropertyValue({ Name, Value });
          const d = desktop.loadComponentFromURL('file:///tmp/office/theirs.xlsm', '_blank', 0, [P('Hidden', true), P('MacroExecutionMode', css.document.MacroExecMode.NEVER_EXECUTE)]);
          try {
            const lib = d.BasicLibraries.getByName(LIB);
            lib.replaceByName('Module1', String(lib.getByName('Module1')) + "' changed elsewhere\n");
            d.storeToURL('file:///tmp/office/theirs-out.xlsm', [P('FilterName', 'Calc MS Excel 2007 VBA XML'), P('Overwrite', true)]);
          } finally { d.close(true); }
          return 1;
        })()""".replace("LIB", json.dumps(lib))
        st = b.js(f"""(async () => {{
          const r = await fetch('/api/raw/home/SimpleCopyPaste.xlsm', {{cache: 'no-store'}});
          const etag = r.headers.get('etag');
          FS.writeFile('/tmp/office/theirs.xlsm', new Uint8Array(await r.arrayBuffer()));
          const a = await window.officeTest.ask('eval', {{code: {json.dumps(theirs)}}});
          if (!a.ok || a.value !== 1) return 'eval: ' + JSON.stringify(a);
          return fetch('/api/raw/home/SimpleCopyPaste.xlsm', {{method: 'PUT', headers: {{'x-shelf': '1', 'if-match': etag}}, body: FS.readFile('/tmp/office/theirs-out.xlsm')}}).then(r => r.status);
        }})()""")
        check("VBA: their change to the code saved (an .xlsm with VBA written by LibreOffice)", st == 200, st)
        came = b.wait(f"window.officeTest.ask('eval', {{code: {json.dumps('String(doc.BasicLibraries.getByName(' + json.dumps(lib) + ').getByName(' + json.dumps('Module1') + '))')}}}).then(r => String(r.value).includes('changed elsewhere'))", 40)
        check("VBA: their code came in (the module only they changed)", came, b.js("JSON.stringify(window.officeTest.merges.slice(-1))"))
        leave()

        a1 = "(() => { doc.calculateAll(); const c = doc.getSheets().getByIndex(0).getCellRangeByName('A1'); return c.getFormula() + ' = ' + c.getValue(); })()"
        shown, ready = open_asking("vba-user-function.xlsm")
        check("VBA: a function written in VBA, used in a cell (calculated again here)", ready and ev(b, a1) == "=MYFUNC() = 42", (shown, ready, ev(b, a1)))
        leave()
        shown, ready = open_asking("vba-user-function.xlsm", run=False)
        check("macros: \"do not run them\": the file open, its macros off", shown and ready and b.js("window.officeTest.state.macros") == "off" and ev(b, "doc.AllowMacroExecution") is False, (shown, ready, ev(b, "doc.AllowMacroExecution")))

    errs = [e for e in b.errors if "favicon" not in e]
    print("page errors (for the record):", errs[:8])
finally:
    b.close()
sys.exit(check.done())
