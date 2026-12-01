"""Round 36: the office's own look of a file while LibreOffice opens under it, in headless
Chromium (tests/cdp.py), run by tests/office28.sh with TEST=office36. ONLY=probegeom: where
LibreOffice draws what (its windows, as its accessibility tells them, and the pixels), printed.

    python3 -I tests/office36.py <http://host:port> <admin name> <password> <work dir>
"""
import base64
import io
import json
import os
import sys
import time
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

if __name__ == '__main__':
    cdp.BASE, NAME, PW, D = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
ok = cdp.Check()

MANIFEST = ('<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">'
            '<manifest:file-entry manifest:full-path="/" manifest:media-type="{mt}"/>'
            '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>')
NS = ('xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
      'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" '
      'xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.2"')


def odf(mt, body, styles=""):
    z = io.BytesIO()
    with zipfile.ZipFile(z, "w", zipfile.ZIP_DEFLATED) as f:
        f.writestr(zipfile.ZipInfo("mimetype"), mt)
        f.writestr("META-INF/manifest.xml", MANIFEST.format(mt=mt))
        f.writestr("content.xml", f'<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}>'
                   f'<office:automatic-styles>{styles}</office:automatic-styles><office:body>{body}</office:body></office:document-content>')
    return z.getvalue()


def cell(c):
    if isinstance(c, (int, float)):
        return f'<table:table-cell office:value-type="float" office:value="{c}"><text:p>{c}</text:p></table:table-cell>'
    if isinstance(c, tuple):
        st, v = c
        return f'<table:table-cell table:style-name="{st}" office:value-type="string"><text:p>{v}</text:p></table:table-cell>'
    return f'<table:table-cell office:value-type="string"><text:p>{c}</text:p></table:table-cell>'


SHEET_STYLES = ('<style:style style:name="bold" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style>'
                '<style:style style:name="fill" style:family="table-cell"><style:table-cell-properties fo:background-color="#ffcc00"/></style:style>'
                '<style:style style:name="wide" style:family="table-column"><style:table-column-properties style:column-width="5cm"/></style:style>')


def ods(sheets):
    body = ""
    for name, rows in sheets:
        cols = '<table:table-column table:default-cell-style-name="Default"/><table:table-column table:style-name="wide" table:default-cell-style-name="Default"/>'
        body += f'<table:table table:name="{name}">{cols}' + "".join("<table:table-row>" + "".join(cell(c) for c in r) + "</table:table-row>" for r in rows) + "</table:table>"
    return odf("application/vnd.oasis.opendocument.spreadsheet", f"<office:spreadsheet>{body}</office:spreadsheet>", SHEET_STYLES)


def calib_ods():
    ws = [round(1.0 + i * 0.137, 3) for i in range(16)]
    hs = [round(0.30 + i * 0.023, 3) for i in range(30)]
    st = "".join(f'<style:style style:name="co{i}" style:family="table-column"><style:table-column-properties style:column-width="{w}cm"/></style:style>' for i, w in enumerate(ws))
    st += "".join(f'<style:style style:name="ro{i}" style:family="table-row"><style:table-row-properties style:row-height="{h}cm" style:use-optimal-row-height="false"/></style:style>' for i, h in enumerate(hs))
    cols = "".join(f'<table:table-column table:style-name="co{i}"/>' for i in range(16))
    rows = "".join(f'<table:table-row table:style-name="ro{i}"><table:table-cell/></table:table-row>' for i in range(30))
    return odf("application/vnd.oasis.opendocument.spreadsheet", f'<office:spreadsheet><table:table table:name="C">{cols}{rows}</table:table></office:spreadsheet>', st), ws, hs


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
    # THEME=day: osada's day colours (LibreOffice's follow)
    if os.environ.get("THEME") == "day":
        b.js("(() => { const v = JSON.parse(localStorage.getItem('x11.theme') || '{}'); v.theme = 'day'; localStorage.setItem('x11.theme', JSON.stringify(v)); return 1; })()")


def office_url(path, ro=True):
    from urllib.parse import quote
    return f"/web/zetaoffice/?loc=home&path={quote('/' + path, safe='')}" + ("&ro=1&via=view&w=1" if ro else "") + "#test"


def open_ro(b, path, secs=300):
    b.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    t0 = time.time()
    b.cmd("Page.navigate", True, url=cdp.BASE + office_url(path))
    ready = b.wait("window.__probe && window.__probe.ready", secs)
    assert ready, f"{path}: not ready: " + json.dumps([b.js("(document.getElementById('loading-text') || {}).textContent"), b.errors[-6:]])
    return round(time.time() - t0, 1)


# LibreOffice's windows as its accessibility tells them: role, name, where on its screen (the canvas)
ACC = r"""(() => {
  const out = [];
  const A = css.accessibility.AccessibleRole;
  const roles = {}; for (const k of Object.keys(A)) roles[A[k]] = k;
  function walk(acc, depth, path) {
    let c; try { c = acc.getAccessibleContext(); } catch (e) { out.push(path + ' ERR ctx ' + msgOf(e)); return; }
    if (!c) return;
    let role = '?', nm = '', n = 0, at = '', size = '';
    try { role = roles[c.getAccessibleRole()] || c.getAccessibleRole(); } catch (e) { role = 'ERR'; }
    try { nm = c.getAccessibleName(); } catch (e) { /* none */ }
    try { n = Number(c.getAccessibleChildCount()); } catch (e) { n = -1; }
    try { const p = c.getLocationOnScreen(); const s = c.getSize(); at = p.X + ',' + p.Y; size = s.Width + 'x' + s.Height; } catch (e) { at = 'ERR ' + msgOf(e).slice(0, 60); }
    out.push(' '.repeat(depth) + role + ' "' + String(nm).slice(0, 40) + '" at ' + at + ' ' + size + ' kids ' + n);
    if (depth > 8 || /TABLE|PARAGRAPH|TEXT|LIST|TREE|PAGE_TAB$|SHAPE|GRAPHIC/.test(role)) return;
    for (let i = 0; i < Math.min(n, 14); i++) { let k; try { k = c.getAccessibleChild(i); } catch (e) { continue; } if (k) walk(k, depth + 1, path + '/' + i); }
  }
  try { walk(frame.getContainerWindow(), 0, ''); } catch (e) { out.push('ERR ' + msgOf(e)); }
  return out;
})()"""

SHEETINFO = r"""(() => {
  const ctrl = doc.getCurrentController();
  const o = {};
  const tryv = (k, f) => { try { o[k] = f(); } catch (e) { o[k] = 'ERR ' + msgOf(e).slice(0, 80); } };
  tryv('firstRow', () => ctrl.getFirstVisibleRow());
  tryv('firstCol', () => ctrl.getFirstVisibleColumn());
  tryv('visible', () => { const r = ctrl.getVisibleRange(); return [r.StartColumn, r.StartRow, r.EndColumn, r.EndRow]; });
  for (const p of ['ZoomValue', 'ZoomType', 'ShowGrid', 'GridColor', 'HasColumnRowHeaders', 'HasSheetTabs', 'HasVerticalScrollBar', 'HasHorizontalScrollBar', 'ShowZeroValues', 'IsValueHighlightingEnabled', 'ShowPageBreaks'])
    tryv(p, () => { const v = ctrl.getPropertyValue(p); return typeof v === 'bigint' ? Number(v) : (typeof v === 'object' && v !== null ? String(v) : v); });
  const sh = ctrl.getActiveSheet();
  tryv('sheet', () => sh.getName());
  tryv('colW', () => { const cs = sh.getColumns(); const a = []; for (let i = 0; i < 6; i++) a.push(cs.getByIndex(i).getPropertyValue('Width')); return a; });
  tryv('rowH', () => { const rs = sh.getRows(); const a = []; for (let i = 0; i < 6; i++) a.push(rs.getByIndex(i).getPropertyValue('Height')); return a; });
  tryv('sel', () => { const s = ctrl.getSelection(); const a = s.getCellAddress ? s.getCellAddress() : s.getRangeAddress(); return JSON.stringify(a, (k, v) => typeof v === 'bigint' ? Number(v) : v); });
  tryv('viewData', () => String(ctrl.getViewData()).slice(0, 300));
  tryv('inputLine', () => 'n/a');
  return o;
})()"""

TEXTINFO = r"""(() => {
  const ctrl = doc.getCurrentController();
  const o = {};
  const tryv = (k, f) => { try { o[k] = f(); } catch (e) { o[k] = 'ERR ' + msgOf(e).slice(0, 80); } };
  const vs = () => ctrl.getViewSettings();
  for (const p of ['ZoomValue', 'ZoomType', 'ShowRulers', 'ShowHoriRuler', 'ShowVertRuler', 'ShowTextBoundaries', 'ShowParaBreaks', 'IsRasterVisible', 'ShowOnlineLayout', 'ShowScrollBarTips', 'HideWhitespace', 'ShowHoriScrollBar', 'ShowVertScrollBar'])
    tryv(p, () => { const v = vs().getPropertyValue(p); return typeof v === 'bigint' ? Number(v) : v; });
  tryv('viewData', () => String(ctrl.getViewData()).slice(0, 300));
  tryv('page', () => { const s = doc.getStyleFamilies().getByName('PageStyles').getByName('Default Page Style'); return [s.getPropertyValue('Width'), s.getPropertyValue('Height'), s.getPropertyValue('LeftMargin'), s.getPropertyValue('TopMargin')]; });
  tryv('visArea', () => { const r = ctrl.getVisibleArea ? ctrl.getVisibleArea() : null; return r && [r.X, r.Y, r.Width, r.Height]; });
  return o;
})()"""

# along a line of the screenshot: runs of one colour [from, length, '#rrggbb']
SCAN = r"""(async (b64, lines) => {
  const bin = atob(b64); const u = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
  const bm = await createImageBitmap(new Blob([u], { type: 'image/png' }));
  const c = new OffscreenCanvas(bm.width, bm.height); const g = c.getContext('2d'); g.drawImage(bm, 0, 0);
  const d = g.getImageData(0, 0, bm.width, bm.height).data, W = bm.width;
  const hex = i => '#' + [d[i], d[i + 1], d[i + 2]].map(v => v.toString(16).padStart(2, '0')).join('');
  const res = {};
  for (const [name, x0, y0, x1, y1] of lines) {
    const runs = []; const n = Math.max(Math.abs(x1 - x0), Math.abs(y1 - y0));
    for (let k = 0; k <= n; k++) {
      const x = Math.round(x0 + (x1 - x0) * k / n), y = Math.round(y0 + (y1 - y0) * k / n);
      const h = hex((y * W + x) * 4); const last = runs[runs.length - 1];
      if (last && last[2] === h) last[1]++; else runs.push([x0 === x1 ? y : x, 1, h]);
    }
    res[name] = runs.length > 120 ? runs.slice(0, 120).concat([['...', runs.length]]) : runs;
  }
  return res;
})"""


def shot(b):
    return b.cmd('Page.captureScreenshot', True, format='png')['data']


def scan(b, lines, data=None):
    return b.js(SCAN + "(" + json.dumps(data or shot(b)) + "," + json.dumps(lines) + ")")


def rects(b):
    return b.js("""JSON.stringify(Object.fromEntries(['topbar', 'officebar', 'qtcanvas', 'side'].map(id => { const e = document.getElementById(id); if (!e) return [id, null]; const r = e.getBoundingClientRect(); return [id, [r.x, r.y, r.width, r.height, e.hidden]]; }).concat([['footer', (() => { const r = document.querySelector('footer.statusbar').getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })()], ['dpr', devicePixelRatio], ['theme', document.documentElement.className]])))""")


def s_probegeom():
    """where LibreOffice draws a sheet and a text, read only, at 1400x900"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    for path, info in (("look.ods", SHEETINFO), ("look.odt", TEXTINFO)):
        step(path, "ready in", open_ro(a, path), "s")
        time.sleep(3)
        print("RECTS", path, rects(a), flush=True)
        print("INFO", path, json.dumps(ev(a, info), indent=1), flush=True)
        print("ACC", path, "\n" + "\n".join(ev(a, ACC) or []), flush=True)
        r = json.loads(rects(a))
        cx, cy, cw, ch = [round(v) for v in r["qtcanvas"][:4]]
        data = shot(a)
        a.screenshot(f"/var/tmp/r36-{path.replace('.', '_')}.png")
        lines = [["row+5", cx, cy + 5, cx + cw - 1, cy + 5], ["row+30", cx, cy + 30, cx + cw - 1, cy + 30], ["row+60", cx, cy + 60, cx + cw - 1, cy + 60],
                 ["col+5", cx + 5, cy, cx + 5, cy + ch - 1], ["col+60", cx + 60, cy, cx + 60, cy + ch - 1], ["col+200", cx + 200, cy, cx + 200, cy + ch - 1],
                 ["bottom-8", cx, cy + ch - 8, cx + cw - 1, cy + ch - 8], ["right-8", cx + cw - 8, cy, cx + cw - 8, cy + ch - 1]]
        for k, v in scan(a, lines, data).items():
            print("SCAN", path, k, json.dumps(v), flush=True)


STYLE = r"""(() => {
  const o = {};
  const tryv = (k, f) => { try { o[k] = f(); } catch (e) { o[k] = 'ERR ' + msgOf(e).slice(0, 100); } };
  const w = frame.getContainerWindow();
  tryv('styleKeys', () => { const s = w.getStyleSettings(); const f = s.getApplicationFont(); return [f.Name, f.Height, f.Weight, f.StyleName]; });
  tryv('fieldFont', () => { const f = w.getStyleSettings().getFieldFont(); return [f.Name, f.Height]; });
  tryv('labelFont', () => { const f = w.getStyleSettings().getLabelFont(); return [f.Name, f.Height]; });
  tryv('faceColor', () => w.getStyleSettings().getFaceColor());
  tryv('cost', () => { const sh = doc.getCurrentController().getActiveSheet(); const t0 = performance.now(); let s = 0; for (let i = 0; i < 300; i++) s += sh.getColumns().getByIndex(i % 50).getPropertyValue('Width'); return [Math.round((performance.now() - t0) * 10) / 10, 'ms for 300 widths']; });
  tryv('cost2', () => { const sh = doc.getCurrentController().getActiveSheet(); const r = sh.getCellRangeByPosition(0, 0, 59, 299); const t0 = performance.now(); const d = r.getDataArray(); return [Math.round((performance.now() - t0) * 10) / 10, 'ms data 60x300', d.length]; });
  tryv('fmts', () => { const sh = doc.getCurrentController().getActiveSheet(); const r = sh.getCellRangeByPosition(0, 0, 59, 299); const t0 = performance.now(); const u = r.getUniqueCellFormatRanges(); const n = u.getCount(); const out = []; for (let i = 0; i < n; i++) { const x = u.getByIndex(i); out.push([x.getRangeAddressesAsString(), x.getPropertyValue('CharWeight'), x.getPropertyValue('CellBackColor'), x.getPropertyValue('HoriJustify')]); } return [Math.round(performance.now() - t0), out]; });
  return o;
})()"""

CANVAS = r"""(() => {
  const c = document.getElementById('qtcanvas');
  const o = { w: c.width, h: c.height, cssW: c.clientWidth, cssH: c.clientHeight };
  for (const t of ['webgl2', 'webgl', 'bitmaprenderer']) { try { o[t] = !!c.getContext(t); } catch (e) { o[t] = 'ERR'; } }
  try { const x = new OffscreenCanvas(c.width, c.height); const g = x.getContext('2d'); g.drawImage(c, 0, 0); const d = g.getImageData(60, 30, 1, 1).data; o.copy = [...d]; } catch (e) { o.copy = 'ERR ' + e.message; }
  return o;
})()"""


def s_probegeom2():
    """the canvas's kind, LibreOffice's fonts, what reading cells costs; a text's pages top to bottom"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    step("look.ods ready in", open_ro(a, "look.ods"), "s")
    time.sleep(2)
    print("CANVAS", json.dumps(a.js(CANVAS)), flush=True)
    print("STYLE", json.dumps(ev(a, STYLE), indent=1), flush=True)
    r = json.loads(rects(a))
    cx, cy, cw, ch = [round(v) for v in r["qtcanvas"][:4]]
    # column widths and row heights LibreOffice draws for widths given: its pixels per twip
    data, cws, chs = calib_ods()
    http(a, "PUT", "/api/raw/home/calib.ods", data)
    step("calib.ods ready in", open_ro(a, "calib.ods"), "s")
    time.sleep(1.5)
    print("GIVEN", json.dumps([cws, chs]), flush=True)
    got = ev(a, "(() => { const sh = doc.getCurrentController().getActiveSheet(); const a = [], b = []; for (let i = 0; i < 16; i++) a.push(sh.getColumns().getByIndex(i).getPropertyValue('Width')); for (let i = 0; i < 30; i++) b.push(sh.getRows().getByIndex(i).getPropertyValue('Height')); return [a, b]; })()")
    data = shot(a)
    sc = scan(a, [["hdr", 0, cy + 10, cw - 1, cy + 10], ["rows", 10, cy, 10, cy + ch - 1]], data)
    xs = [x[0] for x in sc["hdr"] if len(x) == 3 and x[2] in ('#4a3c2d', '#337936') and x[1] == 1]
    ys = [x[0] for x in sc["rows"] if len(x) == 3 and x[2] in ('#4a3c2d', '#337936') and x[1] == 1]
    print("WIDTHS", json.dumps(got), flush=True)
    print("XLINES", xs, flush=True)
    print("YLINES", ys, flush=True)
    step("look.ods ready in", open_ro(a, "look.ods"), "s")
    time.sleep(1.5)
    for theme in ("night", "day"):
        if theme == "day":
            a.js("(() => { const v = JSON.parse(localStorage.getItem('x11.theme') || '{}'); v.theme = 'day'; localStorage.setItem('x11.theme', JSON.stringify(v)); return 1; })()")
            step("look.ods (day) ready in", open_ro(a, "look.ods"), "s")
            time.sleep(2)
            print("THEME", a.js("document.documentElement.className"), flush=True)
        data = shot(a)
        lines = [[f"b{y}", 0, y, 399, y] for y in range(cy + ch - 41, cy + ch)] + [[f"r{x}", x, cy, x, cy + ch - 1] for x in range(cw - 15, cw)]
        for k, v in scan(a, lines, data).items():
            if theme == "day" or k in ("b851", "b858", "r1392", "r1386"):
                print("STRIP", theme, k, json.dumps(v[:50]), flush=True)
    step("look.odt ready in", open_ro(a, "look.odt"), "s")
    time.sleep(2)
    data = shot(a)
    lines = [["x300", cx + 300, cy, cx + 300, cy + ch - 1], ["x293", cx + 293, cy, cx + 293, cy + ch - 1], ["x330", cx + 330, cy, cx + 330, cy + ch - 1],
             ["x400", cx + 400, cy, cx + 400, cy + ch - 1], ["x1000", cx + 1000, cy, cx + 1000, cy + ch - 1]]
    for k, v in scan(a, lines, data).items():
        print("COL", k, json.dumps(v[:60]), flush=True)
    ev(a, "doc.getCurrentController().getViewCursor().jumpToPage(2), 1")
    time.sleep(1)
    data = shot(a)
    for k, v in scan(a, lines[:2], data).items():
        print("COL page 2", k, json.dumps(v[:60]), flush=True)
    print("VIEWDATA page 2", ev(a, "String(doc.getCurrentController().getViewData())"), flush=True)


# which font, size and place LibreOffice's letters are: each region of the screenshot against the
# text drawn by the browser in candidates, the least difference wins
FONTFIT = r"""(async (b64, regions, fonts, base) => {
  const faces = { 'DejaVu Sans': ['DejaVuSans', 'DejaVuSans-Bold'], 'Liberation Sans': ['LiberationSans-Regular', 'LiberationSans-Bold'], 'Noto Sans': ['NotoSans-Regular', 'NotoSans-Bold'], 'Open Sans': ['OpenSans-Regular', 'OpenSans-Bold'], 'Carlito': ['Carlito-Regular', 'Carlito-Bold'] };
  for (const [fam, [r, b]] of Object.entries(faces)) {
    for (const [file, weight] of [[r, '400'], [b, '700']]) { try { const f = new FontFace(fam, `url(${base}soffice.data/instdir/share/fonts/truetype/${file}.ttf)`, { weight }); await f.load(); document.fonts.add(f); } catch (e) { /* none */ } }
  }
  const bin = atob(b64); const u = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
  const bm = await createImageBitmap(new Blob([u], { type: 'image/png' }));
  const c = new OffscreenCanvas(bm.width, bm.height); const g = c.getContext('2d'); g.drawImage(bm, 0, 0);
  const lum = (d, i) => 0.299 * d[i] + 0.587 * d[i + 1] + 0.114 * d[i + 2];
  const out = {};
  for (const R of regions) {
    const tgt = g.getImageData(R.x, R.y, R.w, R.h).data;
    const t = new Float32Array(R.w * R.h); for (let i = 0; i < t.length; i++) t[i] = lum(tgt, i * 4);
    const oc = new OffscreenCanvas(R.w, R.h); const og = oc.getContext('2d', { willReadFrequently: true });
    const best = [];
    for (const fam of R.fonts || fonts) for (const bold of (R.bolds || [!!R.bold])) for (const sx of (R.sxs || [1])) for (let size = R.s0; size <= R.s1 + 1e-6; size += R.step) {
      og.font = `${bold ? 'bold ' : ''}${size}px "${fam}"`;
      const tw = og.measureText(R.text).width * sx;
      for (let by = R.b0; by <= R.b1; by++) for (let dx = -3; dx <= 3; dx++) {
        og.setTransform(1, 0, 0, 1, 0, 0);
        og.fillStyle = R.bg; og.fillRect(0, 0, R.w, R.h); og.fillStyle = R.fg;
        const x = R.align === 'center' ? (R.w - tw) / 2 + dx : R.align === 'right' ? R.w - R.pad - tw + dx : R.pad + dx;
        og.setTransform(sx, 0, 0, 1, Math.round(x), 0);
        og.fillText(R.text, 0, by);
        const d = og.getImageData(0, 0, R.w, R.h).data; let sad = 0;
        for (let i = 0; i < t.length; i++) sad += Math.abs(lum(d, i * 4) - t[i]);
        best.push([Math.round(sad), fam, bold ? 'bold' : '', sx, Math.round(size * 100) / 100, by, Math.round(x), Math.round(tw * 10) / 10]);
      }
    }
    best.sort((a, b) => a[0] - b[0]);
    out[R.name] = best.slice(0, 4);
  }
  return out;
})"""


def s_probefont():
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    step("look.ods ready in", open_ro(a, "look.ods"), "s")
    time.sleep(2)
    data = shot(a)
    ui = dict(s0=10, s1=17, step=0.5, b0=8, b1=20)
    regions = [
        dict(name="tabSecond", x=184, y=851, w=69, h=22, text="Second", align="center", bg="#201810", fg="#ddd2c4", **dict(ui, s0=12, s1=14, fonts=["Noto Sans"])),
        dict(name="tabPrices", x=116, y=851, w=67, h=22, text="Prices", align="center", bg="#17110c", fg="#ddd2c4", bolds=[False, True], **dict(ui, s0=12, s1=14)),
        dict(name="apples", x=44, y=114, w=81, h=16, text="apples", align="left", pad=2, bg="#ffffff", fg="#000000", sxs=[0.94, 0.95, 0.96, 0.965, 0.97, 0.98, 1.0], s0=13.0, s1=13.8, step=0.1, b0=11, b1=14, fonts=["Liberation Sans"]),
        dict(name="name", x=44, y=97, w=78, h=16, text="name", align="left", pad=2, bold=True, bg="#ffffff", fg="#000000", sxs=[0.94, 0.95, 0.96, 0.965, 0.97, 0.98, 1.0], s0=13.0, s1=13.8, step=0.1, b0=11, b1=14, fonts=["Liberation Sans"]),
        dict(name="n12", x=126, y=114, w=182, h=16, text="12", align="right", pad=2, bg="#ffffff", fg="#000000", sxs=[0.94, 0.95, 0.96, 0.965, 0.97, 0.98, 1.0], s0=13.0, s1=13.8, step=0.1, b0=11, b1=14, fonts=["Liberation Sans"]),
    ]
    r = a.js(FONTFIT + "(" + json.dumps(data) + "," + json.dumps(regions) + "," + json.dumps(["DejaVu Sans", "Liberation Sans", "Noto Sans", "Open Sans"]) + ", '/web/zetaoffice/')")
    for k, v in r.items():
        print("FONT", k, json.dumps(v), flush=True)


def cmd_in(b, sid, method, **params):
    """a DevTools command in another target's session (an iframe in its own process)"""
    b.n += 1
    n = b.n
    os.write(b.w, json.dumps({'id': n, 'method': method, 'params': params, 'sessionId': sid}).encode() + b'\0')
    while True:
        m = b._read()
        if m.get('id') == n:
            if 'error' in m:
                raise RuntimeError(f'{method}: {m["error"]}')
            return m.get('result', {})
        b._event(m)

def js_in(b, sid, expr):
    r = cmd_in(b, sid, 'Runtime.evaluate', expression=expr, awaitPromise=True, returnByValue=True)
    if 'exceptionDetails' in r:
        return 'EXC ' + json.dumps(r['exceptionDetails'])[:300]
    return r['result'].get('value')

def frame_sid(b, secs=60):
    """the session of the office's frame in the file page (its own process: Document-Isolation-Policy)"""
    end = time.time() + secs
    seen = set()
    while time.time() < end:
        live = {m['params']['sessionId'] for m in b.events if m.get('method') == 'Target.detachedFromTarget'}
        for m in reversed(b.events):
            if m.get('method') != 'Target.attachedToTarget' or m['params']['targetInfo'].get('type') != 'iframe':
                continue
            sid = m['params']['sessionId']
            if sid in live or sid in seen:
                continue
            try:
                href = js_in(b, sid, 'location.href')
            except Exception:
                href = None
            if isinstance(href, str) and 'embed=1' in href:
                return sid
            if isinstance(href, str) and href.startswith('http') and 'embed=1' not in href:
                seen.add(sid)
        b.js("1")
        time.sleep(0.3)
    return None

def in_frame(b, sid, expr, secs=60):
    end = time.time() + secs
    while time.time() < end:
        try:
            v = js_in(b, sid, expr)
            if v and not (isinstance(v, str) and v.startswith('EXC')):
                return v
        except Exception:
            pass
        time.sleep(0.3)
    return False

def wait_for(f, secs):
    end = time.time() + secs
    while time.time() < end:
        try:
            if f():
                return True
        except Exception:
            pass
        time.sleep(0.5)
    return False


def s_first():
    """the page of a spreadsheet is the office: its look at once in the frame over the page,
    LibreOffice under it, edit in place (no copy of the file made next to it), osada's page aside;
    the next file in the same LibreOffice, "edit" before LibreOffice has it: opened for editing"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    a.cmd("Target.setAutoAttach", True, autoAttach=True, waitForDebuggerOnStart=False, flatten=True)
    http(a, "PUT", "/api/raw/home/first.ods", ods([("Prices", [[("bold", "name"), ("bold", "count")], ["apples", 12], ["pears", 7]])]))
    http(a, "PUT", "/api/raw/home/second.ods", ods([("S", [["second", 2]])]))
    a.load("/files/home/")
    a.wait("typeof navigate === 'function'", 20)
    a.js("sessionStorage.setItem('office.test', '1'); localStorage.removeItem('osada.behind'); 1")
    print("DIP", a.js("JSON.stringify([!!navigator.userAgentData, navigator.userAgentData && navigator.userAgentData.brands])"), flush=True)
    t0 = time.time()
    a.js("navigate('/view/home/first.ods'), 1")
    ok("the office over the page at once", a.wait("!!document.querySelector('iframe.office-frame.shown')", 5))
    sid = frame_sid(a)
    ok("... its frame", sid is not None)
    t_look = in_frame(a, sid, "window.officeTest && window.officeTest.lookMs ? 1 : 0", 30)
    t_l = round(time.time() - t0, 2)
    ok("... osada's look of the sheet in it", bool(t_look), t_l)
    ok("... the bar already there", in_frame(a, sid, "!document.getElementById('officebar').hidden", 5))
    ok("... LibreOffice ready under it, the look gone", in_frame(a, sid, "window.officeTest.state.ready && !document.querySelector('.office-look') ? 1 : 0", 120))
    t_r = round(time.time() - t0, 1)
    print("TIMES first.ods look", t_l, "s; LibreOffice", t_r, "s", flush=True)
    ok("... looking (read only)", in_frame(a, sid, "window.officeTest.readOnly ? 1 : 0", 5))
    t1 = time.time()
    js_in(a, sid, "document.getElementById('edit').click(), 1")
    ok("edit: in place", in_frame(a, sid, "window.officeTest.readOnly === false && !!window.officeTest.editId ? 1 : 0", 30))
    print("TIMES edit", round(time.time() - t1, 2), "s", flush=True)
    js_in(a, sid, "window.officeTest.ask('eval', { code: \"(() => { const s = doc.getSheets().getByIndex(0); s.getCellRangeByName('B2').setValue(13); return 1; })()\" }).then(() => window.officeTest.touch())")
    ok("edit: saved by itself", wait_for(lambda: b"13" in zipfile.ZipFile(io.BytesIO(http(a, "GET", "/api/raw/home/first.ods")[2])).read("content.xml"), 60))
    time.sleep(2)
    names = [e["name"] for e in json.loads(http(a, "GET", "/api/ls/home")[2])["entries"]]
    ok("edit: no copy of the file next to it (base-1.ods)", not any(n.startswith("base-") or n.startswith("mine-") for n in names), names)
    # osada's own page of it: the office goes aside
    js_in(a, sid, "document.getElementById('view').click(), 1")
    ok("view: osada's page of the file (the frame aside)", a.wait("!document.querySelector('iframe.office-frame.shown') && location.pathname === '/view/home/first.ods'", 10))
    a.js("navigate('/files/home/'), 1")
    time.sleep(2)
    # the next file: the same LibreOffice, "edit" at once (before it has the file)
    t0 = time.time()
    a.js("navigate('/view/home/second.ods'), 1")
    ok("next file: the office over the page", a.wait("!!document.querySelector('iframe.office-frame.shown')", 5))
    sid2 = frame_sid(a, 10) or sid
    in_frame(a, sid2, "window.officeTest && window.officeTest.file === '/second.ods' && window.officeTest.lookMs ? 1 : 0", 30)
    js_in(a, sid2, "document.getElementById('edit').click(), 1")
    ok("next file: edit before LibreOffice had it: editing", in_frame(a, sid2, "window.officeTest.file === '/second.ods' && window.officeTest.state.ready && window.officeTest.readOnly === false && !!window.officeTest.editId ? 1 : 0", 60))
    print("TIMES next file to editing", round(time.time() - t0, 1), "s; log", json.dumps(js_in(a, sid2, "window.officeTest.log.slice(-8)")), flush=True)
    js_in(a, sid2, "document.getElementById('close').click(), 1")
    ok("close: back to the folder", a.wait("location.pathname === '/files/home/' && !document.querySelector('iframe.office-frame.shown')", 20))
    errs = [e for e in a.errors if "favicon" not in e and "401" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
    ok("no page errors", not errs, errs[:6])


def s_probeeditdoc():
    """LibreOffice's own Edit Mode (.uno:EditDoc): read only and back without opening the file again?"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    a.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    a.cmd("Page.navigate", True, url=cdp.BASE + office_url("look.ods", ro=False))
    assert a.wait("window.__probe && window.__probe.ready", 300)
    st = "(() => { let ro = null, same = null, mro = null; try { ro = doc.isReadonly(); } catch (e) { ro = 'ERR ' + msgOf(e); } try { const m = frame.getController().getModel(); same = m.getURL(); mro = m.isReadonly(); } catch (e) { same = 'ERR ' + msgOf(e); } return [ro, same, mro, performance.now() | 0]; })()"
    print("EDITDOC start", json.dumps(ev(a, st)), flush=True)
    for i in range(2):
        t0 = time.time()
        print("EDITDOC dispatch", json.dumps(ev(a, "(() => { try { uno('.uno:EditDoc'); return 'sent'; } catch (e) { return 'ERR ' + msgOf(e); } })()")), flush=True)
        for k in range(8):
            time.sleep(0.25)
            print("EDITDOC", i, round(time.time() - t0, 2), json.dumps(ev(a, st)), flush=True)


def s_probetabs():
    """Calc's sheet tabs when the sheet is editable, row by row; the day theme's too"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    for theme in ("night", "day"):
        if theme == "day":
            a.js("(() => { const v = JSON.parse(localStorage.getItem('x11.theme') || '{}'); v.theme = 'day'; localStorage.setItem('x11.theme', JSON.stringify(v)); return 1; })()")
        a.cmd("Page.navigate", True, url="about:blank")
        time.sleep(0.3)
        a.cmd("Page.navigate", True, url=cdp.BASE + office_url("look.ods", ro=False))
        assert a.wait("window.__probe && window.__probe.ready", 300)
        time.sleep(2)
        r = json.loads(rects(a))
        cx, cy, cw, ch = [round(v) for v in r["qtcanvas"][:4]]
        lines = [[f"r{k}", 0, cy + ch - 26 + k, 180, cy + ch - 26 + k] for k in range(26)]
        for k, v in scan(a, lines).items():
            print("TABS", theme, k, json.dumps(v[:40]), flush=True)
    a.js("(() => { const v = JSON.parse(localStorage.getItem('x11.theme') || '{}'); v.theme = 'night'; localStorage.setItem('x11.theme', JSON.stringify(v)); return 1; })()")


def s_xlsx():
    """a spreadsheet not in ODS: its first opening makes LibreOffice's ODS of it, the next shows the look"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    a.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    a.cmd("Page.navigate", True, url=cdp.BASE + office_url("look.ods"))
    assert a.wait("window.__probe && window.__probe.ready", 300)
    st = a.js("(async () => { const r = await window.officeTest.ask('export', { to: '/tmp/office/x.xlsx', filter: 'Calc MS Excel 2007 XML', options: '' }); if (!r.ok) return r.error; return (await fetch('/api/raw/home/x.xlsx', { method: 'PUT', headers: { 'x-shelf': '1' }, body: FS.readFile('/tmp/office/x.xlsx') })).status; })()")
    ok("x.xlsx made", st in (200, 201), st)
    t0 = time.time()
    a.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    a.cmd("Page.navigate", True, url=cdp.BASE + office_url("x.xlsx"))
    ok("x.xlsx: LibreOffice opens it (no look yet: no ODS of it)", a.wait("window.__probe && window.__probe.ready", 300) and not a.js("window.officeTest.lookMs || 0"))
    made = wait_for(lambda: "ods" in json.loads(http(a, "GET", "/api/rendition/home/x.xlsx")[2]).get("parts", []), 40)
    ok("... its view made with LibreOffice's ODS of it", made, http(a, "GET", "/api/rendition/home/x.xlsx")[2][:200])
    got, t_look, t_ready, lp, op = look_then_lo(a, "x.xlsx")
    ok("x.xlsx again: osada's look at once", bool(got), t_look)
    if lp:
        r = json.loads(rects(a))
        d = compare(a, lp, op, [round(v) for v in r["qtcanvas"][:4]], "xlsx")
        ok("x.xlsx: the look as LibreOffice draws it (under 1 % apart, as the eye sees it)", d["soft"] < 1, d)


MAKE_SLIDES = r"""(() => {
  const mk = (factory, filter, to, n, what) => {
    const d = desktop.loadComponentFromURL('private:factory/' + factory, '_blank', 0, [pv('Hidden', true)]);
    const pages = plain(d.getDrawPages());
    for (let i = 1; i < n; i++) pages.insertNewByIndex(i - 1);
    for (let i = 0; i < n; i++) {
      const pg = plain(pages.getByIndex(i));
      if (factory === 'simpress') { try { pg.setPropertyValue('Layout', short(20)); } catch (e) { /* as it is */ } }
      const sh = plain(d.createInstance(what === 'rect' && i === 1 ? 'com.sun.star.drawing.RectangleShape' : 'com.sun.star.drawing.TextShape'));
      pg.add(sh);
      sh.setSize(new css.awt.Size({ Width: 14000, Height: 3000 }));
      sh.setPosition(new css.awt.Point({ X: 2000, Y: 2000 + i * 2500 }));
      if (what === 'rect' && i === 1) sh.setPropertyValue('FillColor', 0x3366cc);
      sh.setString((factory === 'simpress' ? 'slide ' : 'page ') + (i + 1) + ': the quick brown fox');
    }
    d.storeToURL('file://' + to, [pv('FilterName', filter)]);
    d.close(true);
  };
  mk('simpress', 'impress8', '/tmp/office/p.odp', 3, 'rect');
  mk('sdraw', 'draw8', '/tmp/office/d.odg', 2, 'rect');
  return 1;
})()"""


def make_slides():
    a.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    a.cmd("Page.navigate", True, url=cdp.BASE + office_url("look.ods"))
    assert a.wait("window.__probe && window.__probe.ready", 300)
    assert ev(a, MAKE_SLIDES) == 1, "slides made"
    for nm in ("p.odp", "d.odg"):
        st = a.js(f"fetch('/api/raw/home/{nm}', {{method: 'PUT', headers: {{'x-shelf': '1'}}, body: FS.readFile('/tmp/office/{nm}')}}).then(r => r.status)")
        print("made", nm, st, flush=True)


IMPRESS = r"""(() => {
  const ctrl = doc.getCurrentController();
  const o = {};
  const tryv = (k, f) => { try { o[k] = f(); } catch (e) { o[k] = 'ERR ' + msgOf(e).slice(0, 80); } };
  tryv('visArea', () => { const r = ctrl.getVisibleArea(); return [r.X, r.Y, r.Width, r.Height]; });
  for (const p of ['ZoomValue', 'ZoomType', 'ViewOffset', 'VisibleArea', 'IsLayerMode', 'IsMasterPageMode', 'DrawViewMode', 'PageKind'])
    tryv(p, () => { const v = ctrl.getPropertyValue(p); return typeof v === 'bigint' ? Number(v) : (v && typeof v === 'object') ? JSON.stringify(v, (k, x) => typeof x === 'bigint' ? Number(x) : x) : v; });
  tryv('page', () => { const pg = plain(ctrl.getCurrentPage()); return [pg.getPropertyValue('Width'), pg.getPropertyValue('Height'), pg.getPropertyValue('Number')]; });
  tryv('pages', () => Number(plain(doc.getDrawPages()).getCount()));
  tryv('viewData', () => String(ctrl.getViewData()).slice(0, 300));
  return o;
})()"""


def s_probeslides():
    """where Impress and Draw draw what, in the office's page (LibreOffice's bars hidden)"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    make_slides()
    for path in ("p.odp", "d.odg"):
        step(path, "ready in", open_ro(a, path), "s")
        time.sleep(3)
        print("RECTS", path, rects(a), flush=True)
        print("INFO", path, json.dumps(ev(a, IMPRESS), indent=1), flush=True)
        r = json.loads(rects(a))
        cx, cy, cw, ch = [round(v) for v in r["qtcanvas"][:4]]
        lines = [[f"y{k}", cx, cy + k, cx + cw - 1, cy + k] for k in (2, 8, 15, 25, 40, 60, 100, 200, 300, 400, 600, ch - 30, ch - 15, ch - 5)]
        lines += [[f"x{k}", cx + k, cy, cx + k, cy + ch - 1] for k in (3, 10, 30, 60, 100, 150, 200, 230, 260, 300, 400, 700, cw - 30, cw - 7)]
        for k, v in scan(a, lines).items():
            print("SCAN", path, k, json.dumps(v[:60]), flush=True)
        a.screenshot(f"/var/tmp/r36-{path.replace('.', '_')}.png")


def s_slidecmp():
    """Round 37: osada's look of a presentation and of a drawing against LibreOffice's own drawing"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    make_slides()
    for path, flt in (("p.odp", "impress_pdf_Export"), ("d.odg", "draw_pdf_Export")):
        a.cmd("Page.navigate", True, url="about:blank")
        time.sleep(0.3)
        a.cmd("Page.navigate", True, url=cdp.BASE + office_url(path))
        assert a.wait("window.__probe && window.__probe.ready", 300)
        made = a.js("(async () => { const r = await window.officeTest.ask('export', { to: '/tmp/office/v.pdf', filter: '" + flt + "', options: '' }); if (!r.ok) return r.error; const b = FS.readFile('/tmp/office/v.pdf'); const t = (await fetch('/api/ls/home/" + path + "').then(r => r.json())).file.etag; return (await fetch('/api/rendition/home/" + path + "?' + new URLSearchParams({ etag: t.replace(/\"/g, ''), part: 'pdf' }), { method: 'PUT', headers: { 'x-shelf': '1' }, body: b })).status; })()")
        ok(f"{path}: its view made (a PDF)", made == 200, made)
        got, t_look, t_ready, lp, op = look_then_lo(a, path)
        ok(f"{path}: osada's look before LibreOffice", bool(got), t_look)
        print("TIMES", path, "look", t_look, "s; LibreOffice", t_ready, "s; putAt", json.dumps(a.js("window.officeTest.log.filter(l => l.includes('putAt'))")), flush=True)
        if not lp:
            continue
        open(f"/var/tmp/r37-look-{path.replace('.', '_')}.png", "wb").write(base64.b64decode(lp)); open(f"/var/tmp/r37-lo-{path.replace('.', '_')}.png", "wb").write(base64.b64decode(op))
        r = json.loads(rects(a))
        cx, cy, cw, ch = [round(v) for v in r["qtcanvas"][:4]]
        d = compare(a, lp, op, [cx, cy, cw, ch], path)
        ok(f"{path}: the look as LibreOffice draws it (under 1 % apart, as the eye sees it)", d["soft"] < 1, d)
        lines = [["y20", cx, cy + 20, cx + cw - 1, cy + 20], ["y300", cx, cy + 300, cx + cw - 1, cy + 300], ["x30", cx + 30, cy, cx + 30, cy + ch - 1], ["x700", cx + 700, cy, cx + 700, cy + ch - 1],
                 ["vs", cx + cw - 7, cy, cx + cw - 7, cy + ch - 1], ["hs", cx, cy + ch - (33 if path.endswith('odg') else 7), cx + cw - 1, cy + ch - (33 if path.endswith('odg') else 7)], ["tabs", cx, cy + ch - 8, cx + 300, cy + ch - 8]]
        L, O = scan(a, lines, lp), scan(a, lines, op)
        for k in L:
            if L[k] != O[k]:
                print("LINE", path, k, "\n  look", json.dumps(L[k][:24]), "\n  lo  ", json.dumps(O[k][:24]), flush=True)


def s_firstslides():
    """Round 37: a presentation's page is the office too: its look in the frame at once, edit at once,
    the next slide on the look's wheel is where LibreOffice comes"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    a.cmd("Target.setAutoAttach", True, autoAttach=True, waitForDebuggerOnStart=False, flatten=True)
    make_slides()
    a.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    a.cmd("Page.navigate", True, url=cdp.BASE + office_url("p.odp"))
    assert a.wait("window.__probe && window.__probe.ready", 300)
    made = a.js("(async () => { const r = await window.officeTest.ask('export', { to: '/tmp/office/v.pdf', filter: 'impress_pdf_Export', options: '' }); if (!r.ok) return r.error; const t = (await fetch('/api/ls/home/p.odp').then(r => r.json())).file.etag; return (await fetch('/api/rendition/home/p.odp?' + new URLSearchParams({ etag: t.replace(/\"/g, ''), part: 'pdf' }), { method: 'PUT', headers: { 'x-shelf': '1' }, body: FS.readFile('/tmp/office/v.pdf') })).status; })()")
    ok("p.odp: its view", made == 200, made)
    a.load("/files/home/")
    a.wait("typeof navigate === 'function'", 20)
    a.js("sessionStorage.setItem('office.test', '1'); localStorage.removeItem('osada.officeFirst'); 1")
    t0 = time.time()
    a.js("navigate('/view/home/p.odp'), 1")
    ok("presentation: the office over the page at once", a.wait("!!document.querySelector('iframe.office-frame.shown')", 5))
    sid = frame_sid(a)
    got = in_frame(a, sid, "window.officeTest && window.officeTest.file === '/p.odp' && window.officeTest.lookMs ? 1 : 0", 30)
    ok("... its look", bool(got), round(time.time() - t0, 2))
    # the second slide on the look's wheel
    js_in(a, sid, "document.querySelector('.office-look').dispatchEvent(new WheelEvent('wheel', { deltaY: 100, bubbles: true, cancelable: true })), 1")
    ok("... the wheel: the second slide in the look", in_frame(a, sid, "window.officeTest.look && window.officeTest.look.page === 1 ? 1 : 0", 5))
    ok("... LibreOffice ready under it, the look gone", in_frame(a, sid, "window.officeTest.state.ready && !document.querySelector('.office-look') ? 1 : 0", 120))
    print("TIMES p.odp LibreOffice", round(time.time() - t0, 1), "s", flush=True)
    page = in_frame(a, sid, "window.officeTest.ask('eval', { code: \"Number(plain(doc.getCurrentController().getCurrentPage()).getPropertyValue('Number'))\" }).then(r => String(r.value))", 10)
    ok("... LibreOffice on the second slide too", page == "2", page)
    t1 = time.time()
    js_in(a, sid, "document.getElementById('edit').click(), 1")
    ok("edit: at once", in_frame(a, sid, "window.officeTest.readOnly === false && !!window.officeTest.editId ? 1 : 0", 30))
    print("TIMES p.odp edit", round(time.time() - t1, 2), "s", flush=True)
    js_in(a, sid, "window.officeTest.ask('eval', { code: \"(() => { const pg = plain(plain(doc.getDrawPages()).getByIndex(1)); const sh = plain(pg.getByIndex(0)); sh.setString('changed on slide 2'); sh.setPosition(new css.awt.Point({ X: 2500, Y: 4500 })); return 1; })()\" }).then(() => window.officeTest.touch())")
    saved = wait_for(lambda: b"changed on slide 2" in zipfile.ZipFile(io.BytesIO(http(a, "GET", "/api/raw/home/p.odp")[2])).read("content.xml"), 60)
    ok("edit: saved by itself", saved)
    if not saved:
        print("STATE", json.dumps(js_in(a, sid, "JSON.stringify([window.officeTest.state, window.officeTest.log.slice(-10)])")), flush=True)
        print("EVAL", json.dumps(js_in(a, sid, "window.officeTest.ask('eval', { code: \"(() => { const pg = plain(plain(doc.getDrawPages()).getByIndex(1)); return [Number(pg.getCount()), plain(pg.getByIndex(0)).getString(), doc.isModified()]; })()\" })")), flush=True)
    js_in(a, sid, "document.getElementById('close').click(), 1")
    ok("close: back to the folder", a.wait("location.pathname === '/files/home/' && !document.querySelector('iframe.office-frame.shown')", 20))


def s_probemod():
    """does changing a slide's shape through the API mark Impress's document changed?"""
    make_slides()
    for ro in (False, True):
        a.cmd("Page.navigate", True, url="about:blank")
        time.sleep(0.3)
        a.cmd("Page.navigate", True, url=cdp.BASE + office_url("p.odp", ro=ro))
        assert a.wait("window.__probe && window.__probe.ready", 300)
        print("MOD ro" if ro else "MOD editor", json.dumps(ev(a, "(() => { const out = [doc.isModified()]; const pg = plain(plain(doc.getDrawPages()).getByIndex(1)); const sh = plain(pg.getByIndex(0)); sh.setString('x1'); out.push(doc.isModified()); sh.setPosition(new css.awt.Point({ X: 3000, Y: 3000 })); out.push(doc.isModified()); try { doc.setModified(true); out.push(doc.isModified()); } catch (e) { out.push('ERR ' + msgOf(e)); } return out; })()")), flush=True)


def s_keys():
    """looking: osada's own fields (share, a copy's name) take what is typed, LibreOffice not"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    a.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    a.cmd("Page.navigate", True, url=cdp.BASE + office_url("look.ods"))
    assert a.wait("window.__probe && window.__probe.ready", 300)
    ok("looking", a.js("window.officeTest.readOnly"))
    ok("the owner's share button", a.wait("!document.getElementById('share').hidden", 10))
    a.js("document.getElementById('share').click(), 1")
    ok("share: its window", a.wait("!!document.querySelector('.dlg .share-find')", 5))
    a.focus(".dlg .share-find")
    a.type("adm")
    ok("share: what is typed is in its field", a.js("document.querySelector('.dlg .share-find').value") == "adm", a.js("document.querySelector('.dlg .share-find').value"))
    a.js("[...document.querySelectorAll('.dlg button')].find(b => b.textContent === 'search').click(), 1")
    ok("share: the search finds the admin (you)", a.wait("!!document.querySelector('.dlg .share-results tr.person')", 10))
    a.js("[...document.querySelectorAll('.dlg button')].find(b => b.textContent === 'create link').click(), 1")
    ok("share: a link made", a.wait("!!document.querySelector('.dlg td.url')", 10), a.js("document.querySelector('.dlg').textContent.slice(0, 300)"))
    a.key("Escape")
    ok("share: esc closes it", a.wait("!document.querySelector('.dlg')", 5))
    # editing: the same window takes keys too
    a.js("document.getElementById('share').click(), 1")
    ok("share again: its window", a.wait("!!document.querySelector('.dlg .share-find')", 5))
    a.js("document.querySelector('.dlg .dlg-x').click(), 1")
    a.js("document.getElementById('qtcanvas').focus(), 1")
    a.type("zz")
    a.key("Enter")
    time.sleep(1)
    ok("LibreOffice: nothing typed into the sheet while looking", ev(a, "doc.isModified()") is False and a.js("window.officeTest.state.modified") is False)


# two screenshots compared in a box: the share of pixels that differ much, and where most
DIFF = r"""(async (b1, b2, box, bw, bh) => {
  const img = async b64 => { const bin = atob(b64); const u = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
    const bm = await createImageBitmap(new Blob([u], { type: 'image/png' })); const c = new OffscreenCanvas(bm.width, bm.height); const g = c.getContext('2d'); g.drawImage(bm, 0, 0); return g.getImageData(0, 0, bm.width, bm.height); };
  const A = await img(b1), B = await img(b2), W = A.width;
  const [x0, y0, w, h] = box;
  let bad = 0, n = 0; const blocks = new Map();
  for (let y = y0; y < y0 + h; y++) for (let x = x0; x < x0 + w; x++) {
    const i = (y * W + x) * 4; const d = Math.abs(A.data[i] - B.data[i]) + Math.abs(A.data[i + 1] - B.data[i + 1]) + Math.abs(A.data[i + 2] - B.data[i + 2]);
    n++; if (d > 90) { bad++; const k = Math.floor((x - x0) / bw) + ',' + Math.floor((y - y0) / bh); blocks.set(k, (blocks.get(k) || 0) + 1); }
  }
  const top = [...blocks.entries()].sort((a, b) => b[1] - a[1]).slice(0, 14).map(([k, v]) => { const [bx, by] = k.split(',').map(Number); return [x0 + bx * bw, y0 + by * bh, v]; });
  // as the eye sees it: 3 x 3 pixels averaged, a difference of more than a fifth
  let soft = 0, m = 0;
  for (let y = y0; y + 3 <= y0 + h; y += 3) for (let x = x0; x + 3 <= x0 + w; x += 3) {
    let sa = 0, sb = 0;
    for (let dy = 0; dy < 3; dy++) for (let dx = 0; dx < 3; dx++) { const i = ((y + dy) * W + x + dx) * 4; sa += A.data[i] + A.data[i + 1] + A.data[i + 2]; sb += B.data[i] + B.data[i + 1] + B.data[i + 2]; }
    m++; if (Math.abs(sa - sb) / 27 > 50) soft++;
  }
  return { bad: Math.round(bad / n * 10000) / 100, soft: Math.round(soft / m * 10000) / 100, n, top };
})"""


def compare(b, look_png, lo_png, box, label):
    r = b.js(DIFF + "(" + json.dumps(look_png) + "," + json.dumps(lo_png) + "," + json.dumps(box) + ", 50, 25)")
    print("DIFF", label, json.dumps(r), flush=True)
    return r


def look_then_lo(b, path, secs=300):
    """the office page for a file: a screenshot of osada's look, then of LibreOffice in its place"""
    b.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    t0 = time.time()
    b.cmd("Page.navigate", True, url=cdp.BASE + office_url(path))
    got = b.wait("window.officeTest && window.officeTest.lookMs ? window.officeTest.lookMs : 0", 30)
    t_look = round(time.time() - t0, 2)
    # a page's picture may follow the look by a moment (PDF.js)
    b.wait("(() => { const l = window.officeTest.look; return !l || !l.busy || !l.busy.size; })()", 10)
    time.sleep(0.4)
    look_png = shot(b) if got else None
    print("LOOKSTATE", b.js("(() => { const l = window.officeTest.look; const dark = c => { const g = c.getContext('2d'); const d = g.getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 0; i < d.length; i += 4) if (d[i] < 128) n++; return [c.width, c.height, n]; }; return l ? JSON.stringify({ kind: l.kind, dark: l.images ? [...l.images.values()].map(dark) : null, images: l.images ? l.images.size : null, pages: l.pages && l.pages.length, busy: l.busy ? l.busy.size : null, g: l.g || null }) : 'none'; })()"), json.dumps(b.errors[-4:]), flush=True)
    print("SIZES at look", b.js("(() => { const l = window.officeTest.look; const q = document.getElementById('qtcanvas').getBoundingClientRect(); const st = document.querySelector('.stage'); const cv = document.querySelector('.office-look'); return JSON.stringify({ look: l && [l.W, l.H], q: [q.y, q.height], stage: [st.clientWidth, st.clientHeight, st.getBoundingClientRect().y], cv: cv && [cv.style.width, cv.style.height, cv.getBoundingClientRect().y], bar: document.getElementById('officebar').getBoundingClientRect().height, top: document.getElementById('topbar').getBoundingClientRect().height }); })()"), flush=True)
    ready = b.wait("window.__probe && window.__probe.ready && !document.querySelector('.office-look') ? 1 : 0", secs)
    t_ready = round(time.time() - t0, 1)
    time.sleep(1.0)
    lo_png = shot(b)
    print("SIZES at LO", b.js("(() => { const q = document.getElementById('qtcanvas'); const r = q.getBoundingClientRect(); return JSON.stringify({ q: [r.y, r.height, q.width, q.height], bar: document.getElementById('officebar').getBoundingClientRect().height, top: document.getElementById('topbar').getBoundingClientRect().height }); })()"), flush=True)
    return got, t_look, t_ready, look_png, lo_png


def s_lookcmp():
    """osada's look against LibreOffice's own drawing, a sheet and a text"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    got, t_look, t_ready, lp, op = look_then_lo(a, "look.ods")
    ok("sheet: osada's look before LibreOffice", bool(got), t_look)
    print("TIMES look.ods look", t_look, "s (page ms", got, "); LibreOffice", t_ready, "s", flush=True)
    r = json.loads(rects(a))
    cx, cy, cw, ch = [round(v) for v in r["qtcanvas"][:4]]
    if lp:
        open("/var/tmp/r36-look-ods.png", "wb").write(base64.b64decode(lp)); open("/var/tmp/r36-lo-ods.png", "wb").write(base64.b64decode(op))
        d = compare(a, lp, op, [cx, cy, cw, ch], "sheet")
        ok("sheet: the look as LibreOffice draws it (under 1 % apart, as the eye sees it)", d["soft"] < 1, d)
        lines = [["y0", cx, cy, cx + 400, cy], ["y5", cx, cy + 5, cx + 400, cy + 5], ["y24", cx, cy + 24, cx + 400, cy + 24], ["y30", cx, cy + 30, cx + 400, cy + 30], ["y60", cx, cy + 60, cx + 400, cy + 60],
                 ["x5", cx + 5, cy, cx + 5, cy + 80], ["x60", cx + 60, cy, cx + 60, cy + 80], ["x320", cx + 320, cy, cx + 320, cy + 80], ["bot-8", cx, cy + ch - 8, cx + 300, cy + ch - 8], ["bot-14", cx, cy + ch - 14, cx + 300, cy + ch - 14], ["bot-20", cx, cy + ch - 20, cx + 300, cy + ch - 20], ["bot-2", cx, cy + ch - 2, cx + 300, cy + ch - 2], ["hs", cx, cy + ch - 33, cx + 300, cy + ch - 33], ["vs", cx + cw - 7, cy, cx + cw - 7, cy + ch - 1]]
        L, O = scan(a, lines, lp), scan(a, lines, op)
        for k in L:
            if L[k] != O[k]:
                print("LINE", k, "\n  look", json.dumps(L[k][:40]), "\n  lo  ", json.dumps(O[k][:40]), flush=True)
    # a text: its view (the PDF LibreOffice makes) first
    st, etag, _ = http(a, "GET", "/api/raw/home/look.odt")
    assert a.js("window.officeTest && 1")
    pdf_ok = ev(a, "1") is not None
    a.cmd("Page.navigate", True, url="about:blank")
    time.sleep(0.3)
    a.cmd("Page.navigate", True, url=cdp.BASE + office_url("look.odt"))
    assert a.wait("window.__probe && window.__probe.ready", 300)
    made = a.js("(async () => { const r = await window.officeTest.ask('export', { to: '/tmp/office/v.pdf', filter: 'writer_pdf_Export', options: '' }); if (!r.ok) return r.error; const b = FS.readFile('/tmp/office/v.pdf'); const t = (await fetch('/api/ls/home/look.odt').then(r => r.json())).file.etag; const p = await fetch('/api/rendition/home/look.odt?' + new URLSearchParams({ etag: t.replace(/\"/g, ''), part: 'pdf' }), { method: 'PUT', headers: { 'x-shelf': '1' }, body: b }); return p.status; })()")
    ok("text: its view made (a PDF)", made == 200, made)
    got, t_look, t_ready, lp, op = look_then_lo(a, "look.odt")
    ok("text: osada's look before LibreOffice", bool(got), t_look)
    print("TIMES look.odt look", t_look, "s; LibreOffice", t_ready, "s", flush=True)
    if lp:
        open("/var/tmp/r36-look-odt.png", "wb").write(base64.b64decode(lp)); open("/var/tmp/r36-lo-odt.png", "wb").write(base64.b64decode(op))
        d = compare(a, lp, op, [cx, cy, cw, ch], "text")
        ok("text: the look as LibreOffice draws it (under 2 % apart, as the eye sees it: letters a pixel off here and there)", d["soft"] < 2, d)
        lines = [["y105", cx + 290, cy + 105, cx + 1100, cy + 105], ["y108", cx + 290, cy + 108, cx + 1100, cy + 108], ["y123", cx + 290, cy + 123, cx + 1100, cy + 123], ["y126", cx + 290, cy + 126, cx + 1100, cy + 126], ["y20", cx + 250, cy + 20, cx + 1150, cy + 20], ["x300", cx + 300, cy, cx + 300, cy + 200], ["x293", cx + 293, cy, cx + 293, cy + 40], ["x700", cx + 700, cy + 80, cx + 700, cy + 220], ["vs", cx + cw - 7, cy, cx + cw - 7, cy + ch - 1]]
        L, O = scan(a, lines, lp), scan(a, lines, op)
        for k in L:
            if k in ("y105", "y108", "y123", "y126"):
                ink = lambda runs: [x[0] for x in runs if len(x) == 3 and 300 <= x[0] <= 1085 and x[2][1:3] == x[2][3:5] == x[2][5:7] and int(x[2][1:3], 16) < 160]
                li, oi = ink(L[k]), ink(O[k])
                print("INK", k, "look", li[:3], li[-3:], len(li), "lo", oi[:3], oi[-3:], len(oi), flush=True)
            elif L[k] != O[k]:
                print("LINE", k, "\n  look", json.dumps(L[k][:40]), "\n  lo  ", json.dumps(O[k][:40]), flush=True)


if __name__ == '__main__':
    a = cdp.Browser()
    try:
        signin(a)
        ov = a.js("fetch('/api/admin/overview', {headers: {'x-shelf': '1'}}).then(r => r.json())")
        p, me = ov["placement"], ov["me"]
        coop = {"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"}
        p["modules"]["zetaoffice"] = {"kind": "web", "title": "office", "node": me, "site": {"names": [], "under_web": True, "office": True, "content": {"kind": "static"}, "headers": coop}}
        st = a.js(f"fetch('/api/admin/placement', {{method: 'POST', headers: {{'content-type': 'application/json', 'x-shelf': '1'}}, body: {json.dumps(json.dumps(p))}}}).then(r => r.status)")
        assert st == 200, st
        files = {
            "look.ods": ods([("Prices", [[("bold", "name"), ("bold", "count"), ("bold", "note")], ["apples", 12, "a long text that overflows into the next cells"], ["pears", 7, ("fill", "x")], [1.5, 2, 3]]),
                             ("Second", [["s2"]])]),
            "look.odt": odt([f"paragraph {i}: the quick brown fox jumps over the lazy dog" for i in range(60)]),
        }
        for nm, data in files.items():
            print(f"uploaded {nm}: {len(data)} bytes, {http(a, 'PUT', f'/api/raw/home/{nm}', data)[0]}", flush=True)
        ONLY = [x for x in os.environ.get("ONLY", "").split(",") if x]
        for n in ['keys', 'lookcmp', 'first', 'xlsx', 'slidecmp', 'firstslides', 'probemod', 'probeslides', 'probetabs', 'probeeditdoc', 'probegeom', 'probegeom2', 'probefont']:
            if (not ONLY and not n.startswith('probe')) or n in ONLY:
                globals()['s_' + n]()
        errs = [e for e in a.errors if "favicon" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
        print("errors:", json.dumps(errs[:15]))
    finally:
        a.close()
    sys.exit(ok.done())
