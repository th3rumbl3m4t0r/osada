#!/usr/bin/env python3
"""Round 28: the office's merging, the harder cases (TEST=office28_merge tests/office28.sh ...).
Someone else's LibreOffice (a hidden document in the same engine, changed through LibreOffice's
API) saves the file while it is open and changed here: a row inserted, a sheet added, a cell made
bold; a paragraph inserted, a word made bold, a table added; a slide added and a shape moved; and
a reader (read only) taking a change in without saving anything.

    python3 -I tests/office28_merge.py <http://host:port> <admin name> <password> <work dir>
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
check = cdp.Check()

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


def api(b, method, path, body=None):
    js = f"fetch({json.dumps(path)}, {{method: {json.dumps(method)}, headers: {{'content-type': 'application/json', 'x-shelf': '1'}}{', body: ' + json.dumps(json.dumps(body)) if body is not None else ''}}}).then(async r => [r.status, await r.json().catch(() => null)])"
    return b.js(js)


def raw(b, path):
    v = b.js(f"fetch('/api/raw/home/{path}', {{cache: 'no-store'}}).then(async r => [r.headers.get('etag'), [...new Uint8Array(await r.arrayBuffer())]])")
    return v[0], bytes(v[1])


def content(data):
    try:
        return zipfile.ZipFile(io.BytesIO(data)).read("content.xml").decode()
    except Exception as e:  # noqa: BLE001
        return f"not ODF: {e}"


def ev(b, code):
    r = b.js(f"window.officeTest.ask('eval', {{code: {json.dumps(code)}}})")
    return r.get("value") if r and r.get("ok") else ("error: " + str(r))


def until(b, code, want, secs=60):
    """LibreOffice's thread answers `want` to `code` (a merge has come in), and nothing waits to be saved"""
    end = time.time() + secs
    got = None
    while time.time() < end:
        got = ev(b, code)
        if got == want and b.js("!window.officeTest.state.modified && !window.officeTest.state.saving"):
            return True, got
        time.sleep(1)
    return False, got


def opened(b, path, extra="", secs=300):
    b.go(f"/edit/home/{path}")
    href = b.wait("location.pathname.startsWith('/web/') ? location.href : null", 20)
    if not href:
        return None
    b.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.5)
    b.load(href.split("#")[0] + extra + "#test")
    return b.wait("(window.officeTest && window.officeTest.state.ready) || document.getElementById('loading-text').className === 'bad'", secs) and b.js("!!(window.officeTest && window.officeTest.state.ready)")


def close(b):
    b.js("document.getElementById('close').click()")
    b.wait("location.pathname === '/files/home/' && typeof navigate === 'function'", 20)
    time.sleep(1)


FILTERS = {"ods": "calc8", "odt": "writer8", "odp": "impress8"}


def prepare(b, path, body):
    """their LibreOffice: the file as osada has it now, changed by `body` (JavaScript with `d`, the
    document), kept in the engine's files to be saved on top later; gives the etag it was read at"""
    ext = path.rsplit(".", 1)[1]
    code = f"""(() => {{
      const P = (Name, Value) => new css.beans.PropertyValue({{ Name, Value }});
      const d = desktop.loadComponentFromURL('file:///tmp/theirs/in.{ext}', '_blank', 0, [P('Hidden', true)]);
      try {{
        {body}
        d.storeToURL('file:///tmp/theirs/out.{ext}', [P('FilterName', '{FILTERS[ext]}'), P('Overwrite', true)]);
      }} finally {{ d.close(true); }}
      return 1;
    }})()"""
    js = f"""(async () => {{
      const r = await fetch('/api/raw/home/{path}', {{cache: 'no-store'}});
      const etag = r.headers.get('etag');
      try {{ FS.mkdir('/tmp/theirs'); }} catch (e) {{ /* there */ }}
      FS.writeFile('/tmp/theirs/in.{ext}', new Uint8Array(await r.arrayBuffer()));
      const a = await window.officeTest.ask('eval', {{code: {json.dumps(code)}}});
      return a.ok ? etag : 'error: ' + JSON.stringify(a);
    }})()"""
    return b.js(js)


def put_theirs(b, path, etag):
    ext = path.rsplit(".", 1)[1]
    return b.js(f"fetch('/api/raw/home/{path}', {{method: 'PUT', headers: {{'x-shelf': '1', 'if-match': {json.dumps(etag)}}}, body: FS.readFile('/tmp/theirs/out.{ext}')}}).then(r => r.status)")


def case(b, title, path, theirs, mine, probe, want, in_file=()):
    """their change prepared, mine made here, theirs saved at once (before mine is): both end up here and in the file"""
    etag = prepare(b, path, theirs)
    if not (isinstance(etag, str) and etag.startswith('"')):
        check(f"{title}: their change made", False, etag)
        return
    n0 = len(b.js("window.officeTest.merges") or [])
    # typing here just now: mine waits for a pause, theirs is in first (as the case says)
    b.js("window.officeTest.touch && window.officeTest.touch()")
    r = ev(b, f"(() => {{ {mine}; doc.setModified(true); return 1; }})()")
    st = put_theirs(b, path, etag)
    check(f"{title}: their save, mine made here meanwhile", r == 1 and st == 200, (r, st))
    ok, got = until(b, probe, want, 60)
    merges = (b.js("window.officeTest.merges") or [])[n0:]
    check(f"{title}: both here", ok, (got, merges, b.js("window.officeTest.log.slice(-12)")))
    c = content(raw(b, path)[1])
    missing = [w for w in in_file if w not in c]
    check(f"{title}: both in the file", ok and not missing, (missing, c[-600:]))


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
    check("the office suite", api(b, "POST", "/api/admin/placement", p)[0] == 200)
    for path, data in (("m.ods", ods([[f"r{i}", str(i)] for i in range(1, 6)])), ("m.odt", odt(["p one", "p two", "p three", "p four", "p five"]))):
        st = b.js(f"fetch('/api/raw/home/{path}', {{method: 'PUT', headers: {{'x-shelf': '1'}}, body: new Uint8Array({json.dumps(list(data))})}}).then(r => r.status)")
        check(f"{path} in the home", st in (200, 201), st)
    b.load("/files/home/")
    b.wait("typeof navigate === 'function'", 10)

    # ---- a spreadsheet ----
    check("the spreadsheet in the office", opened(b, "m.ods"))
    sh = "doc.getSheets().getByIndex(0)"
    rows = f"[1, 2, 3, 4, 5, 6].map(i => {sh}.getCellRangeByName('A' + i).getString() + '=' + {sh}.getCellRangeByName('B' + i).getString()).join('|')"
    case(b, "a row inserted there, a cell changed here", "m.ods",
         "const s = d.getSheets().getByIndex(0); s.getRows().insertByIndex(2, 1); s.getCellRangeByName('A3').setString('new row'); s.getCellRangeByName('B3').setValue(99);",
         f"{sh}.getCellRangeByName('B5').setValue(50)",
         rows, "r1=1|r2=2|new row=99|r3=3|r4=4|r5=50", ["new row"])
    case(b, "a sheet added there, a cell here", "m.ods",
         "d.getSheets().insertNewByName('Added', 1); d.getSheets().getByName('Added').getCellRangeByName('A1').setString('on a new sheet');",
         f"{sh}.getCellRangeByName('C1').setString('c1 mine')",
         f"doc.getSheets().getElementNames().join(',') + ' ' + (doc.getSheets().hasByName('Added') ? doc.getSheets().getByName('Added').getCellRangeByName('A1').getString() : '') + ' ' + {sh}.getCellRangeByName('C1').getString()",
         "Sheet1,Added on a new sheet c1 mine", ['table:name="Added"', "on a new sheet", "c1 mine"])
    case(b, "a cell made bold there (only its format), a cell here", "m.ods",
         "d.getSheets().getByIndex(0).getCellRangeByName('A1').setPropertyValue('CharWeight', new zetajs.Any(zetajs.type.float, 150));",
         f"{sh}.getCellRangeByName('C2').setString('c2 mine')",
         f"{sh}.getCellRangeByName('A1').getPropertyValue('CharWeight') + ' ' + {sh}.getCellRangeByName('C2').getString()",
         "150 c2 mine", ["c2 mine", 'fo:font-weight="bold"'])
    close(b)

    # ---- a text document ----
    check("the document in the office", opened(b, "m.odt"))
    paras = "[...doc.getText().createEnumeration()].filter(p => p.supportsService('com.sun.star.text.Paragraph')).map(p => p.getString()).join('|')"
    para = "[...doc.getText().createEnumeration()][{}]"
    named = "[...doc.getText().createEnumeration()].find(p => p.getString() === {!r})"
    case(b, "a paragraph inserted there, one changed here", "m.odt",
         "const t = d.getText(); const ps = [...t.createEnumeration()]; const c = t.createTextCursorByRange(ps[1].getEnd()); t.insertControlCharacter(c, css.text.ControlCharacter.PARAGRAPH_BREAK, false); t.insertString(c, 'p inserted', false);",
         f"doc.getText().insertString({para.format(4)}.getEnd(), ' mine', false)",
         paras, "p one|p two|p inserted|p three|p four|p five mine", ["p inserted", "p five mine"])
    case(b, "a word made bold there, a paragraph changed here", "m.odt",
         "const t = d.getText(); const c = t.createTextCursorByRange([...t.createEnumeration()][0].getStart()); c.goRight(2, false); c.goRight(3, true); c.setPropertyValue('CharWeight', new zetajs.Any(zetajs.type.float, 150));",
         f"doc.getText().insertString({named.format('p four')}.getEnd(), ' mine', false)",
         f"(() => {{ const out = []; for (const r of {para.format(0)}.createEnumeration()) out.push(r.getString() + ':' + r.getPropertyValue('CharWeight')); return out.join(',') + ' ' + {paras}; }})()",
         "p :100,one:150 p one|p two|p inserted|p three|p four mine|p five mine", ["p four mine", 'fo:font-weight="bold"'])
    case(b, "a table added there, a paragraph changed here", "m.odt",
         "const t = d.getText(); const tb = d.createInstance('com.sun.star.text.TextTable'); tb.initialize(2, 2); t.insertTextContent(t.getEnd(), tb, false); tb.getCellByName('A1').setString('cell a'); tb.getCellByName('B2').setString('cell d');",
         f"doc.getText().insertString({named.format('p three')}.getEnd(), ' mine', false)",
         f"(() => {{ const ts = doc.getTextTables(); const t = ts.getCount() ? ts.getByIndex(0) : null; return ts.getCount() + ' ' + (t ? t.getCellByName('A1').getString() + ',' + t.getCellByName('B2').getString() : '') + ' ' + {paras}; }})()",
         "1 cell a,cell d p one|p two|p inserted|p three mine|p four mine|p five mine|", ["cell a", "cell d", "p three mine", "p four mine"])
    close(b)

    # ---- a reader: read only, their change comes in, nothing saved ----
    check("the document opened read only", opened(b, "m.odt", "&ro=1"))
    etag0, _ = raw(b, "m.odt")
    etag = prepare(b, "m.odt", "const t = d.getText(); const p = [...t.createEnumeration()][1]; t.insertString(p.getEnd(), ' from elsewhere', false);")
    check("read only: their save", put_theirs(b, "m.odt", etag) == 200)
    ok, got = until(b, f"{para.format(1)}.getString()", "p two from elsewhere", 60)
    check("read only: their change came in", ok, got)
    time.sleep(8)
    etag1, _ = raw(b, "m.odt")
    check("read only: nothing saved from here", etag1 != etag0 and raw(b, "m.odt")[0] == etag1 and not b.js("window.officeTest.state.modified"), (etag0, etag1))
    b.js("document.getElementById('close').click()")
    b.wait("location.pathname === '/files/home/'", 20)
    time.sleep(1)

    # ---- a presentation (made by LibreOffice: two slides, a text box each) ----
    check("back in files for the presentation", b.wait("typeof navigate === 'function'", 10))
    check("the document again, to make a presentation with", opened(b, "m.odt"))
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
      d.storeToURL('file:///tmp/office/m.odp', [P('FilterName', 'impress8'), P('Overwrite', true)]);
      d.close(true);
      return 1;
    })()`}).then(r => r.ok && fetch('/api/raw/home/m.odp', {method: 'PUT', headers: {'x-shelf': '1'}, body: FS.readFile('/tmp/office/m.odp')}).then(x => x.status))""")
    check("m.odp in the home", made in (200, 201), made)
    close(b)
    check("the presentation in the office", opened(b, "m.odp"))
    slides = "(() => { const ps = doc.getDrawPages(); const out = []; for (let i = 0; i < ps.getCount(); i++) { const pg = ps.getByIndex(i); for (let j = 0; j < pg.getCount(); j++) out.push(pg.getByIndex(j).getString()); } return out.join('|') + ' ' + (ps.getCount() > 1 ? ps.getByIndex(1).getByIndex(0).getPosition().X : ''); })()"
    case(b, "a slide added and a shape moved there, a text box changed here", "m.odp",
         "const pgs = d.getDrawPages(); pgs.getByIndex(1).getByIndex(0).setPosition(new css.awt.Point({ X: 5000, Y: 6000 })); const pg = pgs.insertNewByIndex(1); const s = d.createInstance('com.sun.star.drawing.TextShape'); pg.add(s); s.setPosition(new css.awt.Point({ X: 3000, Y: 3000 })); s.setSize(new css.awt.Size({ Width: 9000, Height: 2000 })); s.setString('foxtrot');",
         "const s = doc.getDrawPages().getByIndex(0).getByIndex(0); s.setString(s.getString() + ' mine')",
         slides, "delta mine|echo|foxtrot 5000", ["delta mine", "foxtrot"])
    close(b)

    errs = [e for e in b.errors if "favicon" not in e]
    print("page errors (for the record):", errs[:8])
finally:
    b.close()
sys.exit(check.done())
