"""Round 32: comments, in headless Chromium (tests/cdp.py), run by tests/office28.sh with
TEST=office32. ONLY=probe: what LibreOffice gives for comments (Writer, Calc, Impress), printed.

    python3 -I tests/office32.py <http://host:port> <admin name> <password> <work dir>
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


def open_office(b, path, secs=400, view=False):
    """osada's edit of the file, then its office page again with the tests' hook; seconds to ready"""
    b.load("/files/home/")
    b.wait("typeof navigate === 'function' && !!document.querySelector('.filelist, table')", 20)
    # navigate() may leave this page at once (the office is a page of its own)
    b.js(f"setTimeout(() => navigate({json.dumps('/edit/home/' + path)}), 0), 1")
    href = b.wait("location.pathname.startsWith('/web/') ? location.href : null", 20)
    assert href, "no office page"
    b.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    t0 = time.time()
    b.cmd("Page.navigate", True, url=href.split("#")[0] + "#test")
    ready = b.wait("window.__probe && window.__probe.ready", secs)
    if not ready:
        b.screenshot(f"/var/tmp/r32-notready-{path.replace('.', '_')}.png")
        raise AssertionError(f"{path}: the office did not get ready: " + json.dumps([b.js("(document.getElementById('loading-text') || {}).textContent"), b.js("(document.getElementById('msg') || {}).textContent"), b.js("location.href"), b.errors[-8:]]))
    return round(time.time() - t0, 1)


# in LibreOffice's thread: hidden documents of each kind with comments, their properties, exports
PROBE_WRITER = r"""(() => {
  const out = {};
  const d = desktop.loadComponentFromURL('private:factory/swriter', '_blank', 0, [pv('Hidden', true)]);
  const text = d.getText();
  text.setString('First paragraph: the quick brown fox jumps over the lazy dog.');
  text.getEnd().setString('');
  const cur = text.createTextCursor(); cur.gotoEnd(false);
  text.insertControlCharacter(cur, css.text.ControlCharacter.PARAGRAPH_BREAK, false);
  text.insertString(cur, 'Second paragraph: another quick brown fox.', false);
  const sd = d.createSearchDescriptor(); sd.setSearchString('quick brown');
  const found = plain(d.findFirst(sd));
  const f = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  f.setPropertyValue('Author', 'Probe Person'); f.setPropertyValue('Content', 'first comment'); f.setPropertyValue('Initials', 'PP');
  text.insertTextContent(found, f, true);
  out.props = f.getPropertySetInfo().getProperties().map(p => p.Name);
  out.name1 = plain(f.getPropertyValue('Name'));
  const r = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  r.setPropertyValue('Author', 'Other Person'); r.setPropertyValue('Content', 'a reply');
  try { r.setPropertyValue('ParentName', out.name1); } catch (e) { out.parentErr = msgOf(e); }
  text.insertTextContent(found.getEnd(), r, false);
  try { f.setPropertyValue('Resolved', true); } catch (e) { out.resolvedErr = msgOf(e); }
  const list = dd => { const en = dd.getTextFields().createEnumeration(); const o = [];
    while (en.hasMoreElements()) { const x = plain(en.nextElement()); if (!x.supportsService('com.sun.star.text.textfield.Annotation')) continue;
      const g = n => { try { const v = plain(x.getPropertyValue(n)); return typeof v === 'object' && v ? JSON.parse(JSON.stringify(v, (k, w) => typeof w === 'bigint' ? String(w) : w)) : v; } catch (e) { return 'ERR ' + msgOf(e); } };
      let anchor = ''; try { anchor = x.getAnchor().getString(); } catch (e) { anchor = 'ERR ' + msgOf(e); }
      o.push({ name: g('Name'), parent: g('ParentName'), author: g('Author'), initials: g('Initials'), content: g('Content'), resolved: g('Resolved'), date: g('DateTimeValue'), paraId: g('ParaIdParent'), anchor }); }
    return o; };
  out.fields = list(d);
  d.storeToURL('file:///tmp/office/probe-w.pdf', [pv('FilterName', 'writer_pdf_Export'), pv('FilterOptions', JSON.stringify({ ExportNotes: { type: 'boolean', value: 'true' } }))]);
  d.storeToURL('file:///tmp/office/probe-w.docx', [pv('FilterName', 'MS Word 2007 XML')]);
  d.storeToURL('file:///tmp/office/probe-w.odt', [pv('FilterName', 'writer8')]);
  d.close(true);
  for (const x of ['docx', 'odt']) {
    const e = desktop.loadComponentFromURL('file:///tmp/office/probe-w.' + x, '_blank', 0, [pv('Hidden', true)]);
    out['back_' + x] = list(e);
    e.close(true);
  }
  return out;
})()"""

PROBE_CALC = r"""(() => {
  const out = {};
  const c = desktop.loadComponentFromURL('private:factory/scalc', '_blank', 0, [pv('Hidden', true)]);
  const sh = plain(c.getSheets().getByIndex(0));
  sh.getCellRangeByName('C5').setString('start'); sh.getCellRangeByName('D6').setValue(42); sh.getCellRangeByName('E9').setString('end');
  sh.getCellRangeByName('C8').setString('merged');
  plain(sh.getRows().getByIndex(6)).setPropertyValue('IsVisible', false);
  try { plain(sh.getCellRangeByName('C8:D8')).merge(true); } catch (e) { out.mergeErr = msgOf(e); }
  const an = plain(sh.getAnnotations());
  an.insertNew(new css.table.CellAddress({ Sheet: 0, Column: 3, Row: 5 }), 'note on D6');
  an.insertNew(new css.table.CellAddress({ Sheet: 0, Column: 4, Row: 8 }), 'note on E9\nsecond line');
  out.n = an.getCount();
  out.notes = [];
  for (let i = 0; i < an.getCount(); i++) { const a = plain(an.getByIndex(i)); const p = a.getPosition(); out.notes.push({ col: p.Column, row: p.Row, author: a.getAuthor(), date: a.getDate(), text: a.getString(), shown: a.getIsVisible() }); }
  c.storeToURL('file:///tmp/office/probe-c.html', [pv('FilterName', 'HTML (StarCalc)')]);
  c.storeToURL('file:///tmp/office/probe-c.xlsx', [pv('FilterName', 'Calc MS Excel 2007 XML')]);
  c.close(true);
  const e = desktop.loadComponentFromURL('file:///tmp/office/probe-c.xlsx', '_blank', 0, [pv('Hidden', true)]);
  const an2 = plain(plain(e.getSheets().getByIndex(0)).getAnnotations()); out.back = [];
  for (let i = 0; i < an2.getCount(); i++) { const a = plain(an2.getByIndex(i)); const p = a.getPosition(); out.back.push({ col: p.Column, row: p.Row, author: a.getAuthor(), date: a.getDate(), text: a.getString() }); }
  e.close(true);
  return out;
})()"""

PROBE_IMPRESS = r"""(() => {
  const out = {};
  const p = desktop.loadComponentFromURL('private:factory/simpress', '_blank', 0, [pv('Hidden', true)]);
  const pages = plain(p.getDrawPages());
  const pg = plain(pages.getByIndex(0));
  out.size = [plain(pg.getPropertyValue('Width')), plain(pg.getPropertyValue('Height'))];
  const a = plain(pg.createAndInsertAnnotation());
  try { a.Position = new css.geometry.RealPoint2D({ X: 50, Y: 30 }); out.how = 'attr'; } catch (e) { out.posErr = msgOf(e); try { a.setPosition(new css.geometry.RealPoint2D({ X: 50, Y: 30 })); out.how = 'set'; } catch (e2) { out.posErr2 = msgOf(e2); } }
  try { a.Author = 'Probe Person'; } catch (e) { out.authErr = msgOf(e); }
  try { a.Initials = 'PP'; } catch (e) { /* older */ }
  (a.TextRange || a.getTextRange()).setString('slide comment');
  const list = pg2 => { const en = plain(pg2.createAnnotationEnumeration()); const o = [];
    while (en.hasMoreElements()) { const x = plain(en.nextElement()); const pos = x.Position; o.push({ pos: [pos.X, pos.Y], author: x.Author, initials: x.Initials, text: (x.TextRange || x.getTextRange()).getString(), dt: JSON.parse(JSON.stringify(x.DateTime, (k, w) => typeof w === 'bigint' ? String(w) : w)) }); }
    return o; };
  out.list = list(pg);
  p.storeToURL('file:///tmp/office/probe-p.pdf', [pv('FilterName', 'impress_pdf_Export'), pv('FilterOptions', JSON.stringify({ ExportNotes: { type: 'boolean', value: 'true' } }))]);
  p.storeToURL('file:///tmp/office/probe-p.pptx', [pv('FilterName', 'Impress MS PowerPoint 2007 XML')]);
  p.close(true);
  const e = desktop.loadComponentFromURL('file:///tmp/office/probe-p.pptx', '_blank', 0, [pv('Hidden', true)]);
  out.back = list(plain(plain(e.getDrawPages()).getByIndex(0)));
  e.close(true);
  return out;
})()"""

PDF_ANNOTS = r"""(async () => {
  const pdfjs = await import('/static/pdf.min.mjs');
  pdfjs.GlobalWorkerOptions.workerSrc = '/static/pdf.worker.min.mjs';
  const doc = await pdfjs.getDocument({ data: FS.readFile('%s') }).promise;
  const out = [];
  for (let i = 1; i <= doc.numPages; i++) {
    const p = await doc.getPage(i);
    const v = p.getViewport({ scale: 1 });
    const an = await p.getAnnotations();
    out.push({ page: i, size: [v.width, v.height], annots: an.map(a => ({ subtype: a.subtype, rect: a.rect, contents: a.contentsObj && a.contentsObj.str, title: a.titleObj && a.titleObj.str, id: a.id, inReplyTo: a.inReplyTo, replyType: a.replyType, popupRef: a.popupRef, mod: a.modificationDate, name: a.name, open: a.open })) });
  }
  return out;
})()"""


PROBE2_WRITER = r"""(() => {
  const out = {};
  const dt = ms => { const d = new Date(ms); return new css.util.DateTime({ NanoSeconds: 0, Seconds: d.getUTCSeconds(), Minutes: d.getUTCMinutes(), Hours: d.getUTCHours(), Day: d.getUTCDate(), Month: d.getUTCMonth() + 1, Year: d.getUTCFullYear(), IsUTC: true }); };
  const d = desktop.loadComponentFromURL('private:factory/swriter', '_blank', 0, [pv('Hidden', true)]);
  const text = d.getText();
  text.setString('First paragraph: the quick brown fox jumps over the lazy dog.');
  const sd = d.createSearchDescriptor(); sd.setSearchString('quick brown');
  const found = plain(d.findFirst(sd));
  const f = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  f.setPropertyValue('Author', 'Probe Person'); f.setPropertyValue('Content', 'first comment'); f.setPropertyValue('DateTimeValue', dt(Date.UTC(2026, 10, 30, 12, 34, 56)));
  text.insertTextContent(found, f, true);
  const name1 = plain(f.getPropertyValue('Name'));
  const anchor = plain(f.getAnchor());
  const r = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  r.setPropertyValue('Author', 'Other Person'); r.setPropertyValue('Content', 'a reply (range)'); r.setPropertyValue('ParentName', name1); r.setPropertyValue('DateTimeValue', dt(Date.UTC(2026, 10, 30, 13, 0, 0)));
  anchor.getText().insertTextContent(anchor, r, true);
  // a point comment, then a reply to it: the parent needs a name
  const sd2 = d.createSearchDescriptor(); sd2.setSearchString('lazy');
  const lazy = plain(d.findFirst(sd2));
  const p = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  p.setPropertyValue('Author', 'Point Person'); p.setPropertyValue('Content', 'point comment');
  text.insertTextContent(lazy.getStart(), p, false);
  out.pointName = plain(p.getPropertyValue('Name'));
  try { p.setPropertyValue('Name', 'osada-point'); out.pointNameSet = plain(p.getPropertyValue('Name')); } catch (e) { out.pointNameErr = msgOf(e); }
  const pr = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  pr.setPropertyValue('Author', 'Other Person'); pr.setPropertyValue('Content', 'reply to point'); pr.setPropertyValue('ParentName', plain(p.getPropertyValue('Name')));
  text.insertTextContent(lazy.getStart(), pr, false);
  const list = dd => { const en = dd.getTextFields().createEnumeration(); const o = [];
    while (en.hasMoreElements()) { const x = plain(en.nextElement()); if (!x.supportsService('com.sun.star.text.textfield.Annotation')) continue;
      const g = n => { try { const v = plain(x.getPropertyValue(n)); return v; } catch (e) { return 'ERR'; } };
      const t = g('DateTimeValue');
      let anchor = ''; try { anchor = x.getAnchor().getString(); } catch (e) { anchor = 'ERR'; }
      o.push([g('Author'), g('Content'), 'name=' + g('Name'), 'parent=' + g('ParentName'), 'res=' + g('Resolved'), t ? [t.Year, t.Month, t.Day, t.Hours, t.Minutes, t.Seconds, t.IsUTC].join(',') : '', 'anchor=' + anchor]); }
    return o; };
  out.here = list(d);
  d.storeToURL('file:///tmp/office/p2.docx', [pv('FilterName', 'MS Word 2007 XML')]);
  d.storeToURL('file:///tmp/office/p2.odt', [pv('FilterName', 'writer8')]);
  d.storeToURL('file:///tmp/office/p2.doc', [pv('FilterName', 'MS Word 97')]);
  d.close(true);
  for (const x of ['docx', 'odt', 'doc']) {
    const e = desktop.loadComponentFromURL('file:///tmp/office/p2.' + x, '_blank', 0, [pv('Hidden', true)]);
    out['back_' + x] = list(e);
    e.close(true);
  }
  return out;
})()"""

PROBE2_CALC = r"""(() => {
  const out = {};
  const c = desktop.loadComponentFromURL('private:factory/scalc', '_blank', 0, [pv('Hidden', true)]);
  const sheets = plain(c.getSheets());
  sheets.insertNewByName('Second', 1);
  sheets.insertNewByName('Hidden one', 2);
  const s1 = plain(sheets.getByIndex(0)), s2 = plain(sheets.getByIndex(1)), s3 = plain(sheets.getByIndex(2));
  s1.getCellRangeByName('B2').setString('one');
  // formatting before the data: does the web page start at A1 or at the data?
  plain(s2.getCellRangeByName('A1')).setPropertyValue('CellBackColor', 0xffcc00);
  s2.getCellRangeByName('C5').setString('two'); s2.getCellRangeByName('D7').setValue(7);
  plain(s3).setPropertyValue('IsVisible', false);
  s3.getCellRangeByName('A1').setString('hidden');
  // the author: as LibreOffice's user is when the note is made
  settings({ name: 'Note Writer' });
  plain(s1.getAnnotations()).insertNew(new css.table.CellAddress({ Sheet: 0, Column: 1, Row: 1 }), 'by note writer');
  settings({ name: 'admin' });
  plain(s2.getAnnotations()).insertNew(new css.table.CellAddress({ Sheet: 1, Column: 3, Row: 6 }), 'by admin');
  const notes = dd => { const o = []; const sh = plain(dd.getSheets()); for (let i = 0; i < sh.getCount(); i++) { const an = plain(plain(sh.getByIndex(i)).getAnnotations());
      for (let j = 0; j < an.getCount(); j++) { const a = plain(an.getByIndex(j)); const p = a.getPosition(); let s1 = a.getString(); let s2 = '';
        try { const shp = plain(a.getAnnotationShape()); s2 = shp.getString(); } catch (e) { s2 = 'ERR ' + msgOf(e); }
        o.push([i, p.Column, p.Row, a.getAuthor(), a.getDate(), s1, s2, a.getString()]); } }
    return o; };
  out.here = notes(c);
  const geo = dd => { const o = []; const sh = plain(dd.getSheets()); for (let i = 0; i < sh.getCount(); i++) { const s = plain(sh.getByIndex(i)); const cur = plain(s.createCursor());
      cur.gotoStartOfUsedArea(false); const a = cur.getRangeAddress(); cur.gotoEndOfUsedArea(false); const b = cur.getRangeAddress();
      o.push([s.getName(), plain(s.getPropertyValue('IsVisible')), a.StartColumn, a.StartRow, b.EndColumn, b.EndRow]); } return o; };
  out.geo = geo(c);
  c.storeToURL('file:///tmp/office/p2.html', [pv('FilterName', 'HTML (StarCalc)')]);
  c.storeToURL('file:///tmp/office/p2.xlsx', [pv('FilterName', 'Calc MS Excel 2007 XML')]);
  c.storeToURL('file:///tmp/office/p2.ods', [pv('FilterName', 'calc8')]);
  c.close(true);
  for (const x of ['xlsx', 'ods']) { const e = desktop.loadComponentFromURL('file:///tmp/office/p2.' + x, '_blank', 0, [pv('Hidden', true)]); out['back_' + x] = notes(e); e.close(true); }
  return out;
})()"""

PROBE2_IMPRESS = r"""(() => {
  const out = {};
  const p = desktop.loadComponentFromURL('private:factory/simpress', '_blank', 0, [pv('Hidden', true)]);
  const pg = plain(plain(p.getDrawPages()).getByIndex(0));
  const a = plain(pg.createAndInsertAnnotation());
  a.Position = new css.geometry.RealPoint2D({ X: 50, Y: 30 }); a.Author = 'Probe Person'; a.Initials = 'PP';
  a.DateTime = new css.util.DateTime({ NanoSeconds: 0, Seconds: 0, Minutes: 30, Hours: 12, Day: 30, Month: 11, Year: 2026, IsUTC: true });
  a.TextRange.setString('slide comment');
  const b = plain(pg.createAndInsertAnnotation());
  b.Position = new css.geometry.RealPoint2D({ X: 50, Y: 30 }); b.Author = 'Other'; b.TextRange.setString('reply at the same place');
  const list = pg2 => { const en = plain(pg2.createAnnotationEnumeration()); const o = [];
    while (en.hasMoreElements()) { const x = plain(en.nextElement()); const pos = x.Position; const t = x.DateTime; o.push([pos.X, pos.Y, x.Author, x.TextRange.getString(), t ? [t.Year, t.Month, t.Day, t.Hours, t.Minutes, t.IsUTC].join(',') : '']); }
    return o; };
  out.here = list(pg);
  try { pg.removeAnnotation(b); out.removed = list(pg).length; } catch (e) { out.removeErr = msgOf(e); }
  p.storeToURL('file:///tmp/office/p2.pptx', [pv('FilterName', 'Impress MS PowerPoint 2007 XML')]);
  p.storeToURL('file:///tmp/office/p2.odp', [pv('FilterName', 'impress8')]);
  p.close(true);
  for (const x of ['pptx', 'odp']) { const e = desktop.loadComponentFromURL('file:///tmp/office/p2.' + x, '_blank', 0, [pv('Hidden', true)]); out['back_' + x] = list(plain(plain(e.getDrawPages()).getByIndex(0))); e.close(true); }
  return out;
})()"""


def s_probe2():
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    for nm, code in (("WRITER", PROBE2_WRITER), ("CALC", PROBE2_CALC), ("IMPRESS", PROBE2_IMPRESS)):
        print(nm, json.dumps(ev(a, code), indent=None), flush=True)
    html = a.js("new TextDecoder().decode(FS.readFile('/tmp/office/p2.html'))") or ""
    import re
    body = html[html.find("<body"):]
    print("CALC HTML", re.sub(r' data-sheets-value="[^"]*"', "", body)[:5000], flush=True)


PROBE3_WRITER = r"""(() => {
  const out = {};
  const dt = ms => { const d = new Date(ms); return new css.util.DateTime({ NanoSeconds: 0, Seconds: d.getUTCSeconds(), Minutes: d.getUTCMinutes(), Hours: d.getUTCHours(), Day: d.getUTCDate(), Month: d.getUTCMonth() + 1, Year: d.getUTCFullYear(), IsUTC: true }); };
  const d = desktop.loadComponentFromURL('private:factory/swriter', '_blank', 0, [pv('Hidden', true)]);
  const text = d.getText();
  text.setString('First paragraph: the quick brown fox jumps over the lazy dog.');
  const sd = d.createSearchDescriptor(); sd.setSearchString('quick brown');
  const found = plain(d.findFirst(sd));
  const f = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  f.setPropertyValue('Author', 'Probe Person'); f.setPropertyValue('Content', 'first comment'); f.setPropertyValue('DateTimeValue', dt(Date.UTC(2026, 10, 30, 12, 34, 56)));
  text.insertTextContent(found, f, true);
  try { f.setPropertyValue('ParaId', '1A2B3C4D'); out.paraId = plain(f.getPropertyValue('ParaId')); } catch (e) { out.paraIdErr = msgOf(e); }
  const name1 = plain(f.getPropertyValue('Name'));
  const anchor = plain(f.getAnchor());
  const r = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  r.setPropertyValue('Author', 'Other Person'); r.setPropertyValue('Content', 'a reply'); r.setPropertyValue('ParentName', name1);
  try { r.setPropertyValue('ParaIdParent', plain(f.getPropertyValue('ParaId'))); } catch (e) { out.pipErr = msgOf(e); }
  r.setPropertyValue('DateTimeValue', dt(Date.UTC(2026, 10, 30, 13, 0, 0)));
  try { anchor.getText().insertTextContent(anchor.getEnd(), r, false); } catch (e) { out.replyErr = msgOf(e); }
  const list = dd => { const en = dd.getTextFields().createEnumeration(); const o = [];
    while (en.hasMoreElements()) { const x = plain(en.nextElement()); if (!x.supportsService('com.sun.star.text.textfield.Annotation')) continue;
      const g = n => { try { const v = plain(x.getPropertyValue(n)); return v; } catch (e) { return 'ERR'; } };
      const t = g('DateTimeValue');
      let anchor = ''; try { anchor = x.getAnchor().getString(); } catch (e) { anchor = 'ERR'; }
      o.push([g('Author'), g('Content'), 'name=' + g('Name'), 'parent=' + g('ParentName'), 'pid=' + g('ParaId'), 'pidp=' + g('ParaIdParent'), t ? [t.Year, t.Month, t.Day, t.Hours, t.Minutes, t.Seconds, t.IsUTC].join(',') : '', 'anchor=' + anchor]); }
    return o; };
  out.here = list(d);
  d.storeToURL('file:///tmp/office/p3.docx', [pv('FilterName', 'MS Word 2007 XML')]);
  d.storeToURL('file:///tmp/office/p3.odt', [pv('FilterName', 'writer8')]);
  d.close(true);
  for (const x of ['docx', 'odt']) {
    const e = desktop.loadComponentFromURL('file:///tmp/office/p3.' + x, '_blank', 0, [pv('Hidden', true)]);
    out['back_' + x] = list(e);
    e.close(true);
  }
  return out;
})()"""


def s_probe3():
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    print("WRITER", json.dumps(ev(a, PROBE3_WRITER), indent=None), flush=True)
    import base64
    b64 = a.js("(() => { const b = FS.readFile('/tmp/office/p3.docx'); let s = ''; for (const x of b) s += String.fromCharCode(x); return btoa(s); })()")
    z = zipfile.ZipFile(io.BytesIO(base64.b64decode(b64)))
    for n in ("word/comments.xml", "word/commentsExtended.xml"):
        if n in z.namelist():
            x = z.read(n).decode()
            print(n, x[x.find("<w:comment ") if "<w:comment " in x else x.find("<w15:commentEx"):][:1200], flush=True)


PROBE4_A = r"""(() => {
  const d = doc;
  const sd = d.createSearchDescriptor(); sd.setSearchString('quick brown');
  const found = plain(d.findFirst(sd));
  const f = plain(d.createInstance('com.sun.star.text.textfield.Annotation'));
  f.setPropertyValue('Author', 'Probe Person'); f.setPropertyValue('Content', 'first comment');
  found.getText().insertTextContent(found, f, true);
  globalThis.__f = f;
  return plain(f.getPropertyValue('ParaId'));
})()"""
PROBE4_B = r"""(() => {
  const out = { tries: [] };
  const pid = plain(__f.getPropertyValue('ParaId'));
  const dh = css.frame.DispatchHelper.create(ctx);
  settings({ name: 'Reply Writer' });
  for (const id of [String(parseInt(pid, 16))]) {
    try { dh.executeDispatch(frame, '.uno:ReplyComment', '', 0, [pv('Id', id), pv('Text', 'reply via dispatch ' + id)]); out.tries.push([id, 'ok']); } catch (e) { out.tries.push([id, msgOf(e)]); }
  }
  settings({ name: 'admin' });
  return out;
})()"""
PROBE4_C = r"""(() => {
  const out = {};
  const list = dd => { const en = dd.getTextFields().createEnumeration(); const o = [];
    while (en.hasMoreElements()) { const x = plain(en.nextElement()); if (!x.supportsService('com.sun.star.text.textfield.Annotation')) continue;
      const g = n => { try { const v = plain(x.getPropertyValue(n)); return v; } catch (e) { return 'ERR'; } };
      let anchor = ''; try { anchor = x.getAnchor().getString(); } catch (e) { anchor = 'ERR'; }
      o.push([g('Author'), g('Content'), 'name=' + g('Name'), 'parent=' + g('ParentName'), 'pid=' + g('ParaId'), 'pidp=' + g('ParaIdParent'), 'anchor=' + anchor]); }
    return o; };
  out.here = list(doc);
  doc.storeToURL('file:///tmp/office/p4.docx', [pv('FilterName', 'MS Word 2007 XML')]);
  const e = desktop.loadComponentFromURL('file:///tmp/office/p4.docx', '_blank', 0, [pv('Hidden', true)]);
  out.back_docx = list(e);
  e.close(true);
  return out;
})()"""


def s_probe4():
    step("A opens t.odt:", open_office(a, "t.odt"), "s")
    time.sleep(2)
    print("A", json.dumps(ev(a, PROBE4_A)), flush=True)
    time.sleep(1.5)
    print("B", json.dumps(ev(a, PROBE4_B)), flush=True)
    time.sleep(1.5)
    print("WRITER", json.dumps(ev(a, PROBE4_C), indent=None), flush=True)


MAKE_FILES = r"""(() => {
  const w = desktop.loadComponentFromURL('private:factory/swriter', '_blank', 0, [pv('Hidden', true)]);
  const text = w.getText(), cur = text.createTextCursor();
  for (let i = 1; i <= 8; i++) {
    if (i > 1) text.insertControlCharacter(cur, css.text.ControlCharacter.PARAGRAPH_BREAK, false);
    text.insertString(cur, 'paragraph ' + i + ': the quick brown fox jumps over the lazy dog', false);
  }
  w.storeToURL('file:///tmp/office/c.docx', [pv('FilterName', 'MS Word 2007 XML')]);
  w.storeToURL('file:///tmp/office/m.odt', [pv('FilterName', 'writer8')]);
  w.close(true);
  const c = desktop.loadComponentFromURL('private:factory/scalc', '_blank', 0, [pv('Hidden', true)]);
  const sh = plain(plain(c.getSheets()).getByIndex(0));
  for (let r = 0; r < 6; r++) for (let k = 0; k < 4; k++) sh.getCellByPosition(k, r).setString('r' + r + 'c' + k);
  c.storeToURL('file:///tmp/office/c.xlsx', [pv('FilterName', 'Calc MS Excel 2007 XML')]);
  c.storeToURL('file:///tmp/office/m.ods', [pv('FilterName', 'calc8')]);
  c.close(true);
  const p = desktop.loadComponentFromURL('private:factory/simpress', '_blank', 0, [pv('Hidden', true)]);
  const pages = plain(p.getDrawPages());
  pages.insertNewByIndex(0);
  p.storeToURL('file:///tmp/office/c.pptx', [pv('FilterName', 'Impress MS PowerPoint 2007 XML')]);
  p.storeToURL('file:///tmp/office/m.odp', [pv('FilterName', 'impress8')]);
  p.close(true);
  return 1;
})()"""


def put_fs(b, fs_path, name):
    return b.js(f"fetch('/api/raw/home/{name}', {{method: 'PUT', headers: {{'x-shelf': '1'}}, body: FS.readFile('{fs_path}')}}).then(r => r.status)")


def post(b, name, body):
    st, _, out = http(b, "POST", f"/api/comments/home/{name}", json.dumps(body).encode(), {"content-type": "application/json"})
    try:
        return st, json.loads(out or b"null")
    except ValueError:
        return st, out.decode(errors="replace")


def waiting(b, name):
    st, _, out = http(b, "GET", f"/api/comments/home/{name}")
    return json.loads(out)["ops"] if st == 200 else None


def view_json(b, name):
    st, _, out = http(b, "GET", f"/api/rendition/home/{name}?part=json")
    return json.loads(out) if st == 200 else None


def comments_here(b):
    r = b.js("window.officeTest.ask('comments')")
    return r.get("list") if r and r.get("ok") else r


ME = 'admin'


def s_apply():
    """comments made in the file page wait; an office editing the file takes them in and saves"""
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    ok("files made", ev(a, MAKE_FILES) == 1)
    for f in ("c.docx", "c.xlsx", "c.pptx", "m.odt", "m.ods", "m.odp"):
        ok(f"{f} uploaded", put_fs(a, "/tmp/office/" + f, f) in (200, 201))
    st, r1 = post(a, "c.docx", {"kind": "add", "text": "on the second fox", "anchor": {"page": 1, "quote": "quick brown", "before": "paragraph 2: the ", "after": " fox jumps"}})
    ok("a comment on a text waits", st == 200 and r1["op"]["kind"] == "add", json.dumps([st, r1]))
    st, r2 = post(a, "c.docx", {"kind": "reply", "text": "an answer", "target": r1["op"]["id"]})
    ok("an answer to it waits", st == 200, json.dumps([st, r2]))
    st, bad = post(a, "c.docx", {"kind": "add", "text": "nowhere"})
    ok("a comment needs a place", st == 400, json.dumps([st, bad]))
    st, r3 = post(a, "c.xlsx", {"kind": "add", "text": "cell note", "anchor": {"sheet": "Sheet1", "cell": "B2"}})
    st, r4 = post(a, "c.xlsx", {"kind": "reply", "text": "answer in the note", "target": r3["op"]["id"]})
    st, r5 = post(a, "c.pptx", {"kind": "add", "text": "slide note", "anchor": {"page": 1, "x": 40, "y": 20}})
    st, r6 = post(a, "c.pptx", {"kind": "reply", "text": "slide answer", "target": r5["op"]["id"]})
    ok("they wait", [len(waiting(a, f) or []) for f in ("c.docx", "c.xlsx", "c.pptx")] == [2, 2, 2])
    global ME
    ME = json.loads(http(a, "GET", "/api/comments/home/c.docx")[2])["me"]["name"]
    # taken back: one's own waiting comment
    st, r7 = post(a, "c.docx", {"kind": "add", "text": "never mind", "anchor": {"page": 1, "quote": "lazy dog"}})
    st, r8 = post(a, "c.docx", {"kind": "delete", "target": r7["op"]["id"]})
    ok("one's own waiting comment taken back", st == 200 and r8["op"] is None and len(waiting(a, "c.docx")) == 2, json.dumps([st, r8, waiting(a, "c.docx")]))
    for f in ("c.docx", "c.xlsx", "c.pptx"):
        step(f"A opens {f}:", open_office(a, f), "s")
        got = a.wait("window.officeTest.comments.length && window.officeTest.comments[0]", 40)
        ok(f"{f}: the office took them in", got and len(got["done"]) == 2 and not got["failed"], json.dumps(got))
        got = a.wait("window.officeTest.renditions.find(r => r.part === 'json')", 60)
        ok(f"{f}: saved, its view made with the comments", got and got["status"] == 200 and got["comments"] >= 1, json.dumps([got, a.js("window.officeTest.log.slice(-8)")]))
        ok(f"{f}: none waits any more", waiting(a, f) == [], json.dumps(waiting(a, f)))
        v = view_json(a, f) or {}
        cs = v.get("comments", [])
        if f == "c.docx":
            top = [c for c in cs if c["text"] == "on the second fox"]
            rep = [c for c in cs if c["text"] == "an answer"]
            ok("docx: the comment, by its writer, on its words", len(top) == 1 and top[0]["author"] == ME and top[0]["quote"] == "quick brown", json.dumps(cs))
            ok("docx: the answer is an answer to it", rep and top and rep[0]["parent"] == top[0]["key"], json.dumps(cs))
            para = ev(a, "(() => { for (const c of OC.model(doc, 'text')) if (c.text === 'on the second fox') return c.before; return null; })()")
            ok("docx: on the second paragraph's fox", isinstance(para, str) and "paragraph 2" in para, json.dumps(para))
        elif f == "c.xlsx":
            ok("xlsx: the note on B2 with its answer", any(c["key"] == "Sheet1!B2" and c["text"] == "cell note" and c["replies"] == [{"author": ME, "text": "answer in the note"}] for c in cs), json.dumps(cs))
            g = (v.get("grid") or [{}])[0]
            ok("xlsx: the sheet's grid", g.get("name") == "Sheet1" and g.get("c0") == 0 and g.get("r0") == 0 and g.get("c1") == 3 and g.get("r1") == 5, json.dumps(v.get("grid")))
        else:
            ok("pptx: the comment on its slide, with its answer", any(c["text"] == "slide note" and c["where"]["page"] == 1 and c["replies"] and c["replies"][0]["text"] == "slide answer" for c in cs), json.dumps(cs))
    # in the files themselves: opened again
    for f, want in (("c.docx", "on the second fox"), ("c.xlsx", "cell note"), ("c.pptx", "slide note")):
        step(f"A opens {f} again:", open_office(a, f), "s")
        cs = (comments_here(a) or {}).get("comments", [])
        ok(f"{f}: the comments are in the file", any(c["text"] == want for c in cs), json.dumps(cs))


def s_merge():
    """a comment someone else added (in LibreOffice) comes in with their save, and stays"""
    for f, add, check in (
        ("m.odt", "(() => { const sd = doc.createSearchDescriptor(); sd.setSearchString('lazy dog'); const r = plain(doc.findFirst(sd)); const f = plain(doc.createInstance('com.sun.star.text.textfield.Annotation')); f.setPropertyValue('Author', 'B'); f.setPropertyValue('Content', 'from B'); r.getText().insertTextContent(r, f, true); return 1; })()",
         "OC.model(doc, 'text').some(c => c.text === 'from B')"),
        ("m.ods", "(() => { plain(plain(doc.getSheets().getByIndex(0)).getAnnotations()).insertNew(new css.table.CellAddress({ Sheet: 0, Column: 2, Row: 3 }), 'from B'); return 1; })()",
         "OC.model(doc, 'sheet').some(c => c.full === 'from B')"),
        ("m.odp", "(() => { const pg = plain(plain(doc.getDrawPages()).getByIndex(0)); const a = plain(pg.createAndInsertAnnotation()); a.Author = 'B'; a.TextRange.setString('from B'); return 1; })()",
         "OC.model(doc, 'slides').some(c => c.full === 'from B')"),
    ):
        step(f"A opens {f}:", open_office(a, f), "s")
        step(f"B opens {f}:", open_office(bb, f), "s")
        ok(f"{f}: B adds a comment", ev(bb, add) == 1)
        bb.js("window.officeTest.touch()")
        time.sleep(0.3)
        bb.js("window.officeTest.saveNow()")
        got = bb.wait("window.officeTest.log.some(l => l.includes('\"put\",200'))", 30)
        ok(f"{f}: B saved", got, json.dumps(bb.js("window.officeTest.log.slice(-5)")))
        got = a.wait("window.officeTest.merges.length > 0 && window.officeTest.merges[window.officeTest.merges.length - 1]", 30)
        ok(f"{f}: A took B's save in", got and not got.get("error"), json.dumps(got))
        ok(f"{f}: B's comment is in A's document", ev(a, check) is True, json.dumps([got, comments_here(a)]))
        # A changes something and saves: B's comment stays in the file
        ev(a, {"m.odt": "doc.getText().getEnd().setString(' (A was here)'), 1",
               "m.ods": "doc.getSheets().getByIndex(0).getCellByPosition(0, 0).setString('A was here'), 1",
               "m.odp": "(() => { const pg = plain(plain(doc.getDrawPages()).getByIndex(0)); const s = plain(doc.createInstance('com.sun.star.drawing.RectangleShape')); pg.add(s); s.setPosition(new css.awt.Point({ X: 1000, Y: 1000 })); s.setSize(new css.awt.Size({ Width: 2000, Height: 1000 })); return 1; })()"}[f])
        a.js("window.officeTest.touch()")
        n0 = len(bb.js("window.officeTest.merges"))
        time.sleep(0.3)
        a.js("window.officeTest.saveNow()")
        got = bb.wait(f"window.officeTest.merges.length > {n0}", 30)
        ok(f"{f}: B took A's save in", got)
        ok(f"{f}: B's comment is still there", ev(bb, check) is True, json.dumps(comments_here(bb)))
        ok(f"{f}: and in A's", ev(a, check) is True)


def s_probe5():
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    ev(a, MAKE_FILES)
    put_fs(a, "/tmp/office/c.docx", "p5.docx")
    step("A opens p5.docx:", open_office(a, "p5.docx"), "s")
    code = r"""(() => {
      const out = {};
      const sd = doc.createSearchDescriptor(); sd.setSearchString('quick brown');
      const all = plain(doc.findAll(sd)); out.n = all.getCount();
      const r = plain(all.getByIndex(1));
      out.str = r.getString();
      const f = plain(doc.createInstance('com.sun.star.text.textfield.Annotation'));
      f.setPropertyValue('Author', 'X'); f.setPropertyValue('Content', 'via findAll');
      try { r.getText().insertTextContent(r, f, true); out.a = 'ok'; } catch (e) { out.a = msgOf(e); }
      out.count1 = OC.model(doc, 'text').length;
      const r2 = plain(doc.findFirst(sd));
      const g = plain(doc.createInstance('com.sun.star.text.textfield.Annotation'));
      g.setPropertyValue('Author', 'X'); g.setPropertyValue('Content', 'via findFirst');
      try { r2.getText().insertTextContent(r2, g, true); out.b = 'ok'; } catch (e) { out.b = msgOf(e); }
      const c = doc.getText().createTextCursorByRange(r.getStart()); c.goRight(11, true);
      const h = plain(doc.createInstance('com.sun.star.text.textfield.Annotation'));
      h.setPropertyValue('Author', 'X'); h.setPropertyValue('Content', 'via cursor');
      try { doc.getText().insertTextContent(c, h, true); out.c = 'ok'; } catch (e) { out.c = msgOf(e); }
      out.list = OC.model(doc, 'text').map(x => [x.text, x.quote]);
      return out;
    })()"""
    print("P5", json.dumps(ev(a, code)), flush=True)
    ev(a, "doc.getText().setString(''), 1")


def make_files(b):
    """the test files, made by LibreOffice in b's office page (opened on small.ods)"""
    step("opens small.ods to make files:", open_office(b, "small.ods"), "s")
    assert ev(b, MAKE_FILES) == 1


def file_page(b, name):
    b.load("/files/home/")
    b.wait("typeof navigate === 'function'", 10)
    b.js(f"navigate('/view/home/{name}')")
    return b.wait("!!document.querySelector('.ov') && (!!document.querySelector('.pdf-page canvas') || !!document.querySelector('.sv-grid'))", 30)


def side(b):
    return b.js("(document.querySelector('.ov-side') || {}).innerText || ''")


SELECT = r"""(() => {
  const spans = Array.from(document.querySelectorAll('.pdf-page[data-n="1"] .textLayer span'));
  const s = spans.find(x => x.textContent.includes('paragraph 3'));
  if (!s) return 'no span: ' + spans.length;
  const t = s.firstChild, i = t.nodeValue.indexOf('quick brown');
  const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 11);
  const sel = getSelection(); sel.removeAllRanges(); sel.addRange(r);
  document.querySelector('.pdf-pages').dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
  return 'ok';
})()"""


def s_view():
    """the file page: the view with its comments; one made there goes into the file, everyone sees it"""
    make_files(a)
    for f in ("v.docx", "v.xlsx", "v.pptx"):
        put_fs(a, "/tmp/office/" + f.replace("v.", "c."), f)
    # B edits each once so that each has a view
    for f in ("v.docx", "v.xlsx", "v.pptx"):
        step(f"B opens {f}:", open_office(bb, f), "s")
        got = bb.wait("window.officeTest.renditions.find(r => r.part === 'json')", 40)
        ok(f"{f}: a view with its comments' part", got and got["status"] == 200, json.dumps(got))
    # B stays in v.pptx's office; A and B look at v.docx's page... B edits v.docx
    step("B opens v.docx:", open_office(bb, "v.docx"), "s")
    ok("A: the file page shows the view and its margin", file_page(a, "v.docx"), json.dumps([a.js("location.href"), a.text()[:300], a.errors[-5:]]))
    ok("A: B is there (editing)", a.wait("(document.querySelector('.ov-who') || {}).textContent", 10), side(a))
    ok("A: select words: 'comment' offered", a.js(SELECT) == "ok" and a.wait("!document.querySelector('.ov-float').hidden", 5), json.dumps(a.js(SELECT)))
    a.js("document.querySelector('.ov-float').click()")
    ok("A: the new comment's box, on the words", a.wait("!!document.querySelector('.ov-compose textarea')", 5) and "quick brown" in side(a), side(a))
    a.js("(() => { const t = document.querySelector('.ov-compose textarea'); t.value = 'look at this fox'; t.dispatchEvent(new Event('input')); document.querySelector('.ov-compose .primary').click(); })()")
    ok("A: it waits for the file", a.wait("[...document.querySelectorAll('.ov-card.ov-waiting')].some(c => c.innerText.includes('look at this fox'))", 10), side(a))
    ok("A: its mark on page 1", a.wait("!!document.querySelector('.pdf-page[data-n=\"1\"] .ov-mark')", 5))
    st, r = post(a, "v.docx", {"kind": "add", "text": "x", "anchor": {"page": 1, "quote": "zzz"}})
    post(a, "v.docx", {"kind": "delete", "target": r["op"]["id"]})
    # B's office takes it in, saves, makes the view again: A's page follows
    got = bb.wait("window.officeTest.comments.find(c => c.done.length)", 30)
    ok("B's office took it in", got, json.dumps(bb.js("window.officeTest.log.slice(-6)")))
    t0 = time.time()
    got = a.wait("[...document.querySelectorAll('.ov-card')].some(c => c.innerText.includes('look at this fox') && !c.classList.contains('ov-waiting'))", 60)
    ok("A: the comment is the file's now (the new view)", got, side(a))
    step(f"A's page had the file's comment {time.time() - t0:.1f} s after B took it in")
    ok("A: its mark where LibreOffice put it", a.wait("!!document.querySelector('.pdf-page[data-n=\"1\"] .ov-mark:not(.ov-mark-wait)')", 10))
    # an answer from the page
    a.js("[...document.querySelectorAll('.ov-card')].find(c => c.innerText.includes('look at this fox')).querySelector('.ov-acts .link').click()")
    a.wait("!!document.querySelector('.ov-card .ov-compose textarea')", 5)
    a.js("(() => { const t = document.querySelector('.ov-card .ov-compose textarea'); t.value = 'agreed'; document.querySelector('.ov-card .ov-compose .primary').click(); })()")
    ok("A: the answer waits under it", a.wait("[...document.querySelectorAll('.ov-card')].some(c => c.innerText.includes('look at this fox') && c.innerText.includes('agreed'))", 10), side(a))
    got = a.wait("[...document.querySelectorAll('.ov-card')].some(c => c.innerText.includes('agreed') && !c.querySelector('.ov-wait'))", 60)
    ok("A: the answer is the file's now", got, side(a))
    # resolved from the page
    a.js("[...[...document.querySelectorAll('.ov-card')].find(c => c.innerText.includes('look at this fox')).querySelectorAll('.ov-acts .link')].find(b => b.textContent === 'resolve').click()")
    got = a.wait("![...document.querySelectorAll('.ov-card')].some(c => c.innerText.includes('look at this fox'))", 60)
    ok("A: resolved (hidden unless asked for)", got, side(a))
    for _ in range(30):
        if ev(bb, "OC.model(doc, 'text').some(c => c.text === 'look at this fox' && c.resolved)") is True:
            break
        time.sleep(1)
    ok("B's document has it resolved", ev(bb, "OC.model(doc, 'text').some(c => c.text === 'look at this fox' && c.resolved)") is True, json.dumps(comments_here(bb)))
    ok("the comment taken back is not in the file", not any("zzz" in c["text"] for c in (comments_here(bb) or {}).get("comments", [])), json.dumps(comments_here(bb)))

    # a spreadsheet: its grid, a cell's comment
    step("B opens v.xlsx:", open_office(bb, "v.xlsx"), "s")
    ok("A: the sheet's page", file_page(a, "v.xlsx"), a.text()[:300])
    ok("A: LibreOffice's cells with their addresses", a.js("(document.querySelector('td[data-cell=\"B2\"]') || {}).textContent") == "r1c1" and a.js("[...document.querySelectorAll('.sv-grid thead th')].map(t => t.textContent).join(',')") == ",A,B,C,D",
       json.dumps([a.js("(document.querySelector('td[data-cell=\"B2\"]') || {}).textContent"), a.js("[...document.querySelectorAll('.sv-grid thead th')].map(t => t.textContent).join(',')")]))
    a.js("document.querySelector('td[data-cell=\"C3\"]').click()")
    ok("A: a cell's comment box", a.wait("!!document.querySelector('.ov-compose textarea')", 5) and "C3" in side(a), side(a))
    a.js("(() => { const t = document.querySelector('.ov-compose textarea'); t.value = 'check this cell'; document.querySelector('.ov-compose .primary').click(); })()")
    ok("A: the cell is marked as waiting", a.wait("document.querySelector('td[data-cell=\"C3\"]').classList.contains('sv-noted-wait')", 10))
    got = a.wait("document.querySelector('td[data-cell=\"C3\"]') && document.querySelector('td[data-cell=\"C3\"]').classList.contains('sv-noted') && !document.querySelector('td[data-cell=\"C3\"]').classList.contains('sv-noted-wait')", 60)
    ok("A: the note is the file's now", got, side(a))
    ok("B's document has the note on C3", ev(bb, "OC.model(doc, 'sheet').some(c => c.key === 'Sheet1!C3' && c.full === 'check this cell')") is True, json.dumps(comments_here(bb)))

    # a presentation: a place on a slide
    step("B opens v.pptx:", open_office(bb, "v.pptx"), "s")
    ok("A: the slides' page", file_page(a, "v.pptx"), a.text()[:300])
    a.js("[...document.querySelectorAll('.ov-place')].forEach(b => b.click())")
    a.js("(() => { const p = document.querySelector('.pdf-page[data-n=\"1\"]'); const r = p.getBoundingClientRect(); p.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: r.left + r.width * 0.25, clientY: r.top + r.height * 0.5 })); })()")
    ok("A: a slide's comment box", a.wait("!!document.querySelector('.ov-compose textarea')", 5), side(a))
    a.js("(() => { const t = document.querySelector('.ov-compose textarea'); t.value = 'slide remark'; document.querySelector('.ov-compose .primary').click(); })()")
    got = a.wait("[...document.querySelectorAll('.ov-card')].some(c => c.innerText.includes('slide remark') && !c.classList.contains('ov-waiting'))", 60)
    ok("A: the slide's comment is the file's now", got, side(a))
    pos = ev(bb, "(() => { const c = OC.model(doc, 'slides').find(c => c.full === 'slide remark'); return c ? [c.page, Math.round(c.x), Math.round(c.y)] : null; })()")
    ok("B's document has it where A clicked (a quarter across, half down)", isinstance(pos, list) and pos[0] == 1 and abs(pos[1] - 70) <= 3 and abs(pos[2] - 79) <= 3, json.dumps(pos))
    a.screenshot("/var/tmp/r32-slides-view.png")


def s_people():
    """someone the file is shared with (read only): told when mentioned, comments, answers, may not resolve"""
    make_files(a)
    put_fs(a, "/tmp/office/c.docx", "p.docx")
    step("A opens p.docx (its view):", open_office(a, "p.docx"), "s")
    a.wait("window.officeTest.renditions.find(r => r.part === 'json')", 40)
    # a second account, as an admin makes one on the server (rescue --create prints its password)
    import re
    import subprocess
    out = subprocess.run([os.environ.get("OSADA_BIN", ""), "rescue", "bob", "--create"], env={**os.environ, "OSADA_DATA": D + "/home"}, capture_output=True, text=True, timeout=60)
    m = re.search(r"password[^:]*:\s*(\S+)", out.stdout + out.stderr, re.I)
    if not m:
        ok("a second account (bob) for these checks", False, (out.stdout + out.stderr).replace("\n", " ")[:300] if "password" not in (out.stdout + out.stderr).lower() else "no password found in its output")
        return
    bob_pw = m.group(1)
    time.sleep(6)
    st, _, out = http(a, "POST", "/api/shares", json.dumps({"loc": "home", "path": "/p.docx", "user": "bob", "write": False}).encode(), {"content-type": "application/json"})
    ok("p.docx shared with bob (read only)", st == 200, out[:200])
    bb.cmd("Network.clearBrowserCookies", True)
    bb.load("/signin")
    bb.wait("!!document.querySelector('#si-name')", 10)
    bb.focus("#si-name"); bb.type("bob"); bb.focus("#si-pw"); bb.type(bob_pw); bb.key("Enter")
    ok("bob signed in", bb.wait("location.pathname === '/'", 15))
    bb.load("/files/home/")
    bb.wait("typeof navigate === 'function'", 15)
    ok("bob's browser has its live stream", bb.wait("window.osadaLive && window.osadaLive.conn", 15), json.dumps([bb.js("typeof window.osadaLive"), bb.js("location.href")]))
    bb.js("window.__ev = []; window.osadaLive.on(m => window.__ev.push(m)), 1")
    r = json.loads(http(a, "GET", "/api/comments/home/p.docx?people=1")[2])
    ok("bob may be mentioned", any(p["user"] == "bob" for p in r.get("people", [])), json.dumps(r.get("people")))
    st, r = post(a, "p.docx", {"kind": "add", "text": "@bob have a look", "anchor": {"page": 1, "quote": "lazy dog"}, "mentions": ["bob", "nobody"]})
    ok("the mention: bob told, nobody is not someone who can open it", st == 200 and r["mentioned"] == ["bob"] and r["not_shared"] == ["nobody"], json.dumps(r))
    got = bb.wait("(() => { const t = document.querySelector('#toast'); return t && !t.hidden && t.innerText.includes('mentioned you') ? t.innerText : null; })()", 10)
    ok("bob hears it at once", got and "p.docx" in got, json.dumps([got, bb.js("window.__ev"), bb.js("document.visibilityState")]))
    bb.js("document.querySelector('#toast a').click()")
    ok("bob: 'open it' shows the file with its comments", bb.wait("[...document.querySelectorAll('.ov-card')].some(c => c.innerText.includes('have a look'))", 30), json.dumps([bb.js("location.pathname"), side(bb)]))
    ok("bob may not resolve", not bb.js("[...document.querySelectorAll('.ov-acts .link')].some(b => b.textContent === 'resolve')"))
    bb.js("[...document.querySelectorAll('.ov-card')].find(c => c.innerText.includes('have a look')).querySelector('.ov-acts .link').click()")
    bb.wait("!!document.querySelector('.ov-card .ov-compose textarea')", 5)
    bb.js("(() => { const t = document.querySelector('.ov-card .ov-compose textarea'); t.value = 'on it'; document.querySelector('.ov-card .ov-compose .primary').click(); })()")
    ok("bob answers", bb.wait("[...document.querySelectorAll('.ov-card')].some(c => c.innerText.includes('have a look') && c.innerText.includes('on it') && c.innerText.includes('bob'))", 10), side(bb))
    loc = bb.js("location.pathname.split('/')[2]")
    st, _, out = http(bb, "POST", f"/api/comments/{loc}", json.dumps({"kind": "resolve", "target": r["op"]["id"]}).encode(), {"content-type": "application/json"})
    ok("bob's resolve is refused", st == 400, out[:200])
    # A's office takes them in: bob's answer is his in the file
    got = a.wait("window.officeTest.comments.some(c => c.done.length >= 2) || window.officeTest.comments.reduce((n, c) => n + c.done.length, 0) >= 2", 40)
    ok("A's office took both in", got, json.dumps(a.js("window.officeTest.comments")))
    for _ in range(20):
        cs = (comments_here(a) or {}).get("comments", [])
        if any(c["text"] == "on it" for c in cs):
            break
        time.sleep(1)
    ok("bob's answer is his in the file", any(c["text"] == "on it" and c["author"] == "bob" for c in cs), json.dumps(cs))


def s_probe():
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    w = ev(a, PROBE_WRITER)
    print("WRITER", json.dumps({k: v for k, v in w.items() if k != "props"} if isinstance(w, dict) else w)[:3000], flush=True)
    print("WRITER PROPS", w.get("props") if isinstance(w, dict) else None, flush=True)
    print("WRITER PDF", json.dumps(a.js(PDF_ANNOTS % "/tmp/office/probe-w.pdf"), indent=1), flush=True)
    c = ev(a, PROBE_CALC)
    print("CALC", json.dumps(c, indent=1), flush=True)
    html = a.js("new TextDecoder().decode(FS.readFile('/tmp/office/probe-c.html'))")
    print("CALC HTML", (html or "")[:6000], flush=True)
    import base64
    for f in ("probe-c.xlsx", "probe-w.docx"):
        b64 = a.js(f"(() => {{ const b = FS.readFile('/tmp/office/{f}'); let s = ''; for (const x of b) s += String.fromCharCode(x); return btoa(s); }})()")
        z = zipfile.ZipFile(io.BytesIO(base64.b64decode(b64)))
        print(f, z.namelist(), flush=True)
        for n in z.namelist():
            if "comment" in n.lower() or "vml" in n.lower():
                print("  ", n, z.read(n).decode(errors="replace")[:1500], flush=True)
    p = ev(a, PROBE_IMPRESS)
    print("IMPRESS", json.dumps(p, indent=1), flush=True)
    print("IMPRESS PDF", json.dumps(a.js(PDF_ANNOTS % "/tmp/office/probe-p.pdf"), indent=1), flush=True)


a = cdp.Browser()
bb = cdp.Browser()
try:
    signin(a)
    ov = a.js("fetch('/api/admin/overview', {headers: {'x-shelf': '1'}}).then(r => r.json())")
    p, me = ov["placement"], ov["me"]
    coop = {"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"}
    p["modules"]["zetaoffice"] = {"kind": "web", "title": "office", "node": me, "site": {"names": [], "under_web": True, "office": True, "content": {"kind": "static"}, "headers": coop}}
    st = a.js(f"fetch('/api/admin/placement', {{method: 'POST', headers: {{'content-type': 'application/json', 'x-shelf': '1'}}, body: {json.dumps(json.dumps(p))}}}).then(r => r.status)")
    assert st == 200, st
    files = {
        "small.ods": ods([["a", "b", "c"], ["d", "e", "f"]]),
        "t.odt": odt([f"paragraph {i}: the quick brown fox jumps over the lazy dog" for i in range(60)]),
    }
    for nm, data in files.items():
        print(f"uploaded {nm}: {len(data)} bytes, {http(a, 'PUT', f'/api/raw/home/{nm}', data)[0]}", flush=True)
    signin(bb)
    ONLY = [x for x in os.environ.get("ONLY", "").split(",") if x]
    for n in ['apply', 'merge', 'view', 'people', 'probe', 'probe2', 'probe3', 'probe4', 'probe5']:
        if (not ONLY and not n.startswith('probe')) or n in ONLY:
            globals()['s_' + n]()
    errs = [e for e in a.errors + bb.errors if "favicon" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
    print("errors:", json.dumps(errs[:15]))
finally:
    a.close()
    bb.close()
sys.exit(ok.done())
