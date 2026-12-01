"""Round 33: osada's toolbar and sidebar around LibreOffice, in headless Chromium (tests/cdp.py),
run by tests/office28.sh with TEST=office33. ONLY=probe: what LibreOffice gives for hiding its own
bars and for the state of its commands, printed.

    python3 -I tests/office33.py <http://host:port> <admin name> <password> <work dir>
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
        b.screenshot(f"/var/tmp/r33-notready-{path.replace('.', '_')}.png")
        raise AssertionError(f"{path}: the office did not get ready: " + json.dumps([b.js("(document.getElementById('loading-text') || {}).textContent"), b.js("(document.getElementById('msg') || {}).textContent"), b.js("location.href"), b.errors[-8:]]))
    return round(time.time() - t0, 1)



def put_fs(b, fs_path, name):
    return b.js(f"fetch('/api/raw/home/{name}', {{method: 'PUT', headers: {{'x-shelf': '1'}}, body: FS.readFile('{fs_path}')}}).then(r => r.status)")


# where LibreOffice's windows are: the frame's, the document's inside it; its bars
GEOM = r"""(() => {
  const lm = plain(frame.getPropertyValue('LayoutManager'));
  const ps = w => { const r = w.getPosSize(); return [r.X, r.Y, r.Width, r.Height]; };
  const els = lm.getElements().map(e => { const x = plain(e); let u = ''; try { u = x.ResourceURL; } catch (err) { u = 'ERR ' + msgOf(err); } let v = null; try { v = lm.isElementVisible(u); } catch (err) { v = 'ERR'; } return u + ' ' + v; });
  const ctrl = doc.getCurrentController();
  return { frame: ps(frame.getContainerWindow()), comp: ps(frame.getComponentWindow()), lmVisible: lm.isVisible(), els,
    docking: (() => { try { const a = lm.getCurrentDockingArea(); return [a.X, a.Y, a.Width, a.Height]; } catch (e) { return 'ERR ' + msgOf(e); } })() };
})()"""

LISTEN = r"""(() => {
  globalThis.__st = [];
  const parser = css.util.URLTransformer.create(ctx);
  const out = {};
  for (const c of CMDS) {
    const L = zetajs.unoObject([css.frame.XStatusListener], {
      statusChanged(e) {
        const t0 = performance.now();
        let v; try { v = zetajs.fromAny(e.State); } catch (x) { v = e.State; }
        let s; try { s = v === undefined ? 'undefined' : typeof v === 'object' && v !== null ? JSON.stringify(v, (k, w) => typeof w === 'bigint' ? String(w) : w) : String(v) + ' (' + typeof v + ')'; } catch (x) { s = 'ERR ' + msgOf(x); }
        let en; try { en = e.IsEnabled; } catch (x) { en = '?'; }
        __st.push([Date.now() % 100000, c, en, s.slice(0, 200)]);
        globalThis.__stMs = (globalThis.__stMs || 0) + performance.now() - t0;
      },
      disposing() {},
    });
    const box = { val: new css.util.URL({ Complete: c }) };
    parser.parseStrict(box);
    const u = box.val;
    let d = null;
    try { d = frame.queryDispatch(u, '', 0); } catch (e) { out[c] = 'ERR ' + msgOf(e); continue; }
    if (!d) { out[c] = 'no dispatch'; continue; }
    try { d.addStatusListener(L, u); out[c] = 'ok'; } catch (e) { out[c] = 'ERR ' + msgOf(e); }
  }
  return out;
})()"""

# the screenshot as bands of rows alike (top to bottom): y0-y1, the mean colour, how varied
BANDS = r"""(async (b64) => {
  const bin = atob(b64); const u = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
  const bm = await createImageBitmap(new Blob([u], { type: 'image/png' }));
  const c = new OffscreenCanvas(bm.width, bm.height); const g = c.getContext('2d'); g.drawImage(bm, 0, 0);
  const d = g.getImageData(0, 0, bm.width, bm.height).data, W = bm.width;
  const rows = [];
  for (let y = 0; y < bm.height; y++) {
    let r = 0, gg = 0, bb = 0, v = 0; const n = W;
    for (let x = 0; x < W; x++) { const i = (y * W + x) * 4; r += d[i]; gg += d[i + 1]; bb += d[i + 2]; }
    r /= n; gg /= n; bb /= n;
    for (let x = 0; x < W; x += 4) { const i = (y * W + x) * 4; v += Math.abs(d[i] - r) + Math.abs(d[i + 1] - gg) + Math.abs(d[i + 2] - bb); }
    rows.push([r, gg, bb, v / (W / 4)]);
  }
  const out = []; let s = 0;
  for (let y = 1; y <= rows.length; y++) {
    const a = rows[s], b = rows[y];
    if (y === rows.length || Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]) > 12 || Math.abs(a[3] - b[3]) > 12) {
      const m = rows.slice(s, y); const avg = k => Math.round(m.reduce((t, x) => t + x[k], 0) / m.length);
      out.push(s + '-' + (y - 1) + ' rgb(' + avg(0) + ',' + avg(1) + ',' + avg(2) + ') var ' + avg(3));
      s = y;
    }
  }
  return out;
})"""


def bands(b, label):
    import base64
    d = b.cmd('Page.captureScreenshot', True, format='png')['data']
    r = b.js(BANDS + "(" + json.dumps(d) + ")")
    print("BANDS", label, json.dumps(r), flush=True)


TEXT_CMDS = ['.uno:Bold', '.uno:Italic', '.uno:Underline', '.uno:Strikeout', '.uno:CharFontName', '.uno:FontHeight', '.uno:StyleApply',
             '.uno:LeftPara', '.uno:CenterPara', '.uno:RightPara', '.uno:JustifyPara', '.uno:DefaultBullet', '.uno:DefaultNumbering',
             '.uno:Undo', '.uno:Redo', '.uno:Color', '.uno:CharBackColor', '.uno:StatePageNumber', '.uno:StateWordCount', '.uno:Zoom',
             '.uno:InsertAnnotation', '.uno:TrackChanges', '.uno:SuperScript', '.uno:SubScript', '.uno:LanguageStatus', '.uno:Sidebar']
SHEET_CMDS = ['.uno:Bold', '.uno:Italic', '.uno:CharFontName', '.uno:FontHeight', '.uno:AlignLeft', '.uno:AlignHorizontalCenter', '.uno:AlignRight',
              '.uno:WrapText', '.uno:ToggleMergeCells', '.uno:NumberFormatCurrency', '.uno:NumberFormatPercent', '.uno:Undo', '.uno:Redo',
              '.uno:StateTableCell', '.uno:StatusDocPos', '.uno:AutoFilter', '.uno:FreezePanes', '.uno:InputLineVisible', '.uno:Zoom',
              '.uno:BackgroundColor', '.uno:Color', '.uno:StatusSelectionMode', '.uno:RowColSelCount', '.uno:InsertAnnotation', '.uno:Name']


def listen(b, cmds):
    return ev(b, "globalThis.CMDS = " + json.dumps(cmds) + "; " + LISTEN)


def states(b):
    return ev(b, "JSON.stringify(globalThis.__st.splice(0))")


def s_probe2():
    """the state of commands; Calc's formula bar with LibreOffice's bars hidden"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    step("A opens t.odt:", open_office(a, "t.odt"), "s")
    print("LISTEN", json.dumps(listen(a, TEXT_CMDS)), flush=True)
    time.sleep(1)
    print("STATES at first", states(a), flush=True)
    ev(a, "uno('.uno:Bold'), 1")
    time.sleep(0.5)
    print("STATES after bold", states(a), flush=True)
    ev(a, "(() => { const vc = doc.getCurrentController().getViewCursor(); vc.gotoStart(false); vc.goDown(5, false); return 1; })()")
    time.sleep(0.5)
    print("STATES after moving", states(a), flush=True)
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    bands(a, "sheet as it opens")
    print("LISTEN", json.dumps(listen(a, SHEET_CMDS)), flush=True)
    time.sleep(1)
    print("STATES sheet at first", states(a), flush=True)
    ev(a, "(() => { const s = plain(doc.getCurrentController().getActiveSheet()); doc.getCurrentController().select(s.getCellRangeByName('B2')); return 1; })()")
    time.sleep(0.5)
    print("STATES sheet B2", states(a), flush=True)
    ev(a, "(() => { const lm = plain(frame.getPropertyValue('LayoutManager')); lm.setVisible(false); return 1; })()")
    time.sleep(1.5)
    bands(a, "sheet, LibreOffice's bars hidden")
    print("STATES sheet hidden", states(a), flush=True)


def s_probe3():
    """where the status listener fails"""
    step("A opens t.odt:", open_office(a, "t.odt"), "s")
    code = r"""(() => { const out = [];
      try {
        const parser = css.util.URLTransformer.create(ctx); out.push('parser');
        const url = new css.util.URL({ Complete: '.uno:Bold' }); out.push('url ' + url.Complete);
        const p = parser.parseStrict(url); out.push('parsed ' + (Array.isArray(p) ? 'array ' + p.length + ' ' + JSON.stringify(p.map(x => typeof x)) : typeof p) + ' url.Main=' + url.Main);
        const u = Array.isArray(p) ? p[1] : url; out.push('u ' + (u && u.Complete) + ' main ' + (u && u.Main));
        const d = frame.queryDispatch(u, '', 0); out.push('d ' + !!d);
        const L = zetajs.unoObject([css.frame.XStatusListener], {
          statusChanged(e) { try { out.push('event keys ' + Object.keys(e).join(',') + ' en ' + e.IsEnabled + ' url ' + (e.FeatureURL && e.FeatureURL.Complete) + ' state ' + JSON.stringify(zetajs.fromAny(e.State))); } catch (x) { out.push('in event ' + x.stack); } },
          disposing() {},
        }); out.push('listener');
        d.addStatusListener(L, u); out.push('added');
      } catch (e) { out.push('ERR ' + (e.stack || e)); }
      return out; })()"""
    print("PROBE3", json.dumps(ev(a, code), indent=1), flush=True)


# the page asks LibreOffice's thread for its state every 20 ms: the longest wait is how long it stood still
PING = r"""(() => { window.__ping = { max: 0, n: 0, sum: 0, stop: false };
  const go = async () => { while (!__ping.stop) { const t = performance.now(); await window.officeTest.ask('state', {}); const d = performance.now() - t; __ping.max = Math.max(__ping.max, d); __ping.n++; __ping.sum += d; await new Promise(r => setTimeout(r, 20)); } };
  go(); return 1; })()"""


def typing(b, label, n=30):
    b.js(PING)
    t0 = time.time()
    for i in range(n):
        b.key("ArrowDown" if i % 2 == 0 else "x")
        time.sleep(0.05)
    time.sleep(1)
    p = b.js("(() => { __ping.stop = true; return { max: Math.round(__ping.max), avg: Math.round(__ping.sum / Math.max(1, __ping.n)), n: __ping.n }; })()")
    st = ev(b, "(() => { const n = (globalThis.__st || []).length; const ms = Math.round(globalThis.__stMs || 0); globalThis.__st = []; globalThis.__stMs = 0; return { events: n, jsMs: ms }; })()")
    step(label, f"{n} keys in {round(time.time() - t0, 1)} s; LibreOffice's answers to the page: {p}; status events {st}")


def s_probe4():
    """the state of commands, and what listening costs while typing"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    step("A opens t.odt:", open_office(a, "t.odt"), "s")
    a.js("document.getElementById('qtcanvas').focus(), 1")
    typing(a, "no listeners:")
    print("LISTEN", json.dumps(listen(a, TEXT_CMDS)), flush=True)
    time.sleep(1)
    print("STATES at first", states(a), flush=True)
    ev(a, "uno('.uno:Bold'), 1")
    time.sleep(0.5)
    print("STATES after bold (uno)", states(a), flush=True)
    typing(a, f"{len(TEXT_CMDS)} listeners:")
    ev(a, "(() => { const vc = doc.getCurrentController().getViewCursor(); vc.gotoStart(false); vc.goDown(5, false); return 1; })()")
    time.sleep(0.5)
    print("STATES after moving", states(a), flush=True)
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    a.js("document.getElementById('qtcanvas').focus(), 1")
    print("LISTEN", json.dumps(listen(a, SHEET_CMDS)), flush=True)
    time.sleep(1)
    print("STATES sheet at first", states(a), flush=True)
    ev(a, "(() => { const s = plain(doc.getCurrentController().getActiveSheet()); doc.getCurrentController().select(s.getCellRangeByName('A1:B2')); return 1; })()")
    time.sleep(0.5)
    print("STATES sheet A1:B2", states(a), flush=True)
    typing(a, f"sheet, {len(SHEET_CMDS)} listeners:")


# which commands each kind has (a dispatch), and their state now
AVAIL = r"""(() => {
  const out = {};
  for (const c of CMDS) {
    let d = null, u = null;
    try { u = urlOf(c); d = frame.queryDispatch(u, '', 0); } catch (e) { out[c] = 'ERR ' + msgOf(e); continue; }
    if (!d) { out[c] = '-'; continue; }
    let got = 'no state';
    const L = zetajs.unoObject([css.frame.XStatusListener], { statusChanged(e) { let on = true; try { on = e.IsEnabled; } catch (x) {} got = (on ? '' : '(off) ') + JSON.stringify(stateOf(e.State)); }, disposing() {} });
    try { d.addStatusListener(L, u); d.removeStatusListener(L, u); } catch (e) { got = 'ERR ' + msgOf(e); }
    out[c] = got.slice(0, 160);
  }
  return out;
})()"""

CANDIDATES = ['.uno:Undo', '.uno:Redo', '.uno:StyleApply', '.uno:CharFontName', '.uno:FontHeight', '.uno:Bold', '.uno:Italic', '.uno:Underline', '.uno:Strikeout',
              '.uno:SuperScript', '.uno:SubScript', '.uno:Color', '.uno:FontColor', '.uno:CharBackColor', '.uno:BackColor', '.uno:BackgroundColor', '.uno:SetDefault', '.uno:ResetAttributes',
              '.uno:LeftPara', '.uno:CenterPara', '.uno:RightPara', '.uno:JustifyPara', '.uno:AlignLeft', '.uno:AlignHorizontalCenter', '.uno:AlignRight', '.uno:AlignBlock',
              '.uno:AlignTop', '.uno:AlignVCenter', '.uno:AlignBottom', '.uno:CellVertTop', '.uno:CellVertCenter', '.uno:CellVertBottom',
              '.uno:DefaultBullet', '.uno:DefaultNumbering', '.uno:IncrementIndent', '.uno:DecrementIndent',
              '.uno:InsertTable', '.uno:InsertGraphic', '.uno:HyperlinkDialog', '.uno:InsertAnnotation', '.uno:SearchDialog', '.uno:Sidebar', '.uno:InsertPagebreak',
              '.uno:WrapText', '.uno:ToggleMergeCells', '.uno:MergeCells', '.uno:NumberFormatCurrency', '.uno:NumberFormatPercent', '.uno:NumberFormatDecimal', '.uno:NumberFormatStandard',
              '.uno:NumberFormatIncDecimals', '.uno:NumberFormatDecDecimals', '.uno:InsertRowsBefore', '.uno:InsertRowsAfter', '.uno:InsertColumnsBefore', '.uno:InsertColumnsAfter',
              '.uno:DeleteRows', '.uno:DeleteColumns', '.uno:SortAscending', '.uno:SortDescending', '.uno:DataFilterAutoFilter', '.uno:AutoFilter', '.uno:AutoSum', '.uno:FunctionDialog',
              '.uno:FreezePanes', '.uno:InsertObjectChart', '.uno:SetBorderStyle', '.uno:FormatPaintbrush',
              '.uno:InsertPage', '.uno:DeletePage', '.uno:DuplicatePage', '.uno:Text', '.uno:Rect', '.uno:Ellipse', '.uno:Line', '.uno:BasicShapes', '.uno:Presentation', '.uno:AssignLayout',
              '.uno:StatePageNumber', '.uno:StateWordCount', '.uno:StatusDocPos', '.uno:StateTableCell', '.uno:StatusSelectionMode', '.uno:RowColSelCount', '.uno:Zoom', '.uno:ZoomPlus',
              '.uno:ZoomMinus', '.uno:ZoomIn', '.uno:ZoomOut', '.uno:ZoomPage', '.uno:Context', '.uno:PageStatus', '.uno:LayoutStatus', '.uno:Size', '.uno:Position', '.uno:InsertMode', '.uno:ModifiedStatus',
              '.uno:StateSum', '.uno:Save', '.uno:TrackChanges', '.uno:ShowAnnotations', '.uno:InputLineVisible', '.uno:SpellOnline', '.uno:Navigator']


def s_probe5():
    """the commands each kind has, their state; fonts and styles; LibreOffice's sidebar"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    step("A opens small.ods to make files:", open_office(a, "small.ods"), "s")
    assert ev(a, r"""(() => { const p = desktop.loadComponentFromURL('private:factory/simpress', '_blank', 0, [pv('Hidden', true)]);
      p.storeToURL('file:///tmp/office/p.odp', [pv('FilterName', 'impress8')]); p.close(true);
      const g = desktop.loadComponentFromURL('private:factory/sdraw', '_blank', 0, [pv('Hidden', true)]);
      g.storeToURL('file:///tmp/office/g.odg', [pv('FilterName', 'draw8')]); g.close(true); return 1; })()""") == 1
    print("put", put_fs(a, "/tmp/office/p.odp", "p.odp"), put_fs(a, "/tmp/office/g.odg", "g.odg"), flush=True)
    ev(a, "globalThis.CMDS = " + json.dumps(CANDIDATES) + ", 1")
    print("AVAIL sheet", json.dumps(ev(a, AVAIL)), flush=True)
    print("BARS hidden at open?", ev(a, "plain(frame.getPropertyValue('LayoutManager')).isVisible()"), flush=True)
    print("FONTS", json.dumps(ev(a, "fonts()")), flush=True)
    for nm in ["t.odt", "p.odp", "g.odg"]:
        step(f"A opens {nm}:", open_office(a, nm), "s")
        ev(a, "globalThis.CMDS = " + json.dumps(CANDIDATES) + ", 1")
        print("AVAIL", nm, json.dumps(ev(a, AVAIL)), flush=True)
        if nm == "t.odt":
            print("STYLES", json.dumps(ev(a, "styles()")), flush=True)
            bands(a, "text: rows")
            print("sidebar toggle:", ev(a, "uno('.uno:Sidebar'), 'ok'"), flush=True)
            time.sleep(1)
            print("AVAIL sidebar after", json.dumps(ev(a, "globalThis.CMDS = ['.uno:Sidebar']; " + AVAIL)), flush=True)
            print("uno bold:", ev(a, "uno('.uno:Bold'), 'ok'"), "font size 20:", ev(a, "uno('.uno:FontHeight', [['FontHeight.Height', 20, 'float']]), 'ok'"),
                  "colour:", ev(a, "uno('.uno:Color', [['Color', 16711680, 'long']]), 'ok'"), "style:", ev(a, "uno('.uno:StyleApply', [['Style', 'Heading 1'], ['FamilyName', 'ParagraphStyles']]), 'ok'"), flush=True)
            time.sleep(0.5)
            ev(a, "globalThis.CMDS = ['.uno:Bold', '.uno:FontHeight', '.uno:Color', '.uno:StyleApply', '.uno:CharFontName', '.uno:Undo']; 1")
            print("AFTER", json.dumps(ev(a, AVAIL)), flush=True)
            print("menus:", json.dumps(ev(a, "bars(true)")), json.dumps(ev(a, GEOM)), flush=True)
            print("no menus:", json.dumps(ev(a, "bars(false)")), flush=True)
            ev(a, "uno('.uno:Undo'), uno('.uno:Undo'), uno('.uno:Undo'), uno('.uno:Undo'), doc.setModified(false), 1")
            time.sleep(3)


def state_of(b, c):
    return b.js(f"(window.officeTest.states[{json.dumps(c)}] || null)")


def click(b, sel):
    return b.js(f"(() => {{ const e = document.querySelector({json.dumps(sel)}); if (!e) return 'none'; if (e.disabled) return 'disabled'; e.click(); return 'ok'; }})()")


def choose(b, sel, value):
    return b.js(f"(() => {{ const e = document.querySelector({json.dumps(sel)}); if (!e) return 'none'; if (![...e.options].some(o => o.value === {json.dumps(value)})) return 'no such option: ' + [...e.options].map(o => o.value).slice(0, 12).join('|'); e.value = {json.dumps(value)}; e.dispatchEvent(new Event('change')); return 'ok'; }})()")


def text_of(b, sel):
    return b.js(f"(document.querySelector({json.dumps(sel)}) || {{}}).textContent || ''")


def settle(b, secs=20):
    """the office has saved what was changed (leaving asks otherwise)"""
    return b.wait("(() => { const s = window.officeTest.state; return !s.modified && !s.saving; })()", secs)


LM = "(() => { const lm = plain(frame.getPropertyValue('LayoutManager')); return { visible: lm.isVisible(), menubar: lm.isElementVisible('private:resource/menubar/menubar') }; })()"


def png(w=16, h=16):
    """a red square, a PNG with its checksums right"""
    import base64
    import struct
    import zlib
    raw = b"".join(b"\x00" + b"\xc9\x21\x1e" * w for _ in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return base64.b64encode(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")).decode()


PNG = png()


def s_bar():
    """osada's bar around LibreOffice: its own bars hidden, the commands and their state"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    a.js("localStorage.removeItem('osada.office.side'), 1")
    step("A opens t.odt:", open_office(a, "t.odt"), "s")
    ok("the bar is there", a.js("!document.getElementById('officebar').hidden && document.querySelectorAll('#officebar .ob-btn').length > 20"))
    lm = ev(a, LM)
    ok("LibreOffice's own bars are hidden", lm == {"visible": False, "menubar": False}, lm)
    geom = ev(a, GEOM)
    ok("its document fills its window", geom["comp"][1] == 0 and geom["comp"][3] == geom["frame"][3], geom)
    ok("the states came", a.wait("Object.keys(window.officeTest.states).length > 25", 10), a.js("Object.keys(window.officeTest.states).length"))
    ok("where: page 1 of", a.wait("document.getElementById('where').textContent.includes('Page 1 of')", 10), [text_of(a, "#where"), state_of(a, ".uno:StatePageNumber"), state_of(a, ".uno:StateWordCount")])
    ok("the words counted", "words" in text_of(a, "#count"), text_of(a, "#count"))
    ok("the zoom", text_of(a, "#zoom-v") == "100%", text_of(a, "#zoom-v"))
    ok("the fonts listed", a.wait("document.querySelectorAll('#officebar .ob-font option').length > 20", 10))
    ok("the font shown", a.js("document.querySelector('#officebar .ob-font').value") == "Liberation Serif", a.js("document.querySelector('#officebar .ob-font').value"))
    ok("the style shown", a.wait("document.querySelector('#officebar .ob-style').value === 'Default Paragraph Style'", 10), a.js("document.querySelector('#officebar .ob-style').value"))
    ok("undo off at first", a.js("document.querySelector('#officebar button[aria-label^=\"undo\"]').disabled"))
    ev(a, "(() => { const vc = doc.getCurrentController().getViewCursor(); vc.gotoStart(false); vc.gotoEndOfLine(true); return 1; })()")
    ok("bold: clicked", click(a, "#officebar button[aria-label^='bold']") == "ok")
    ok("bold is on in the document", a.wait("(window.officeTest.states['.uno:Bold'] || {}).v === true", 10), state_of(a, ".uno:Bold"))
    ok("the bold button shows it", a.wait("document.querySelector(\"#officebar button[aria-label^='bold']\").classList.contains('on')", 5))
    ok("undo on, and says what", a.wait("!document.querySelector('#officebar button[aria-label^=\"undo\"]').disabled", 5), a.js("document.querySelector('#officebar button[aria-label^=\"undo\"]').title"))
    ok("size 20: chosen", choose(a, "#officebar .ob-size", "20") == "ok")
    ok("size 20 in the document", a.wait("((window.officeTest.states['.uno:FontHeight'] || {}).v || {}).Height === 20", 10), state_of(a, ".uno:FontHeight"))
    ok("font: chosen", choose(a, "#officebar .ob-font", "Carlito") == "ok")
    ok("Carlito in the document", a.wait("((window.officeTest.states['.uno:CharFontName'] || {}).v || {}).Name === 'Carlito'", 10), state_of(a, ".uno:CharFontName"))
    ok("style: chosen", choose(a, "#officebar .ob-style", "Heading 1") == "ok")
    ok("Heading 1 in the document", a.wait("((window.officeTest.states['.uno:StyleApply'] || {}).v || {}).StyleName === 'Heading 1'", 10), state_of(a, ".uno:StyleApply"))
    ok("colour: the palette opens", click(a, "#officebar .ob-split .ob-more") == "ok" and a.wait("!!document.querySelector('.ob-pop .ob-c')", 5))
    ok("a red picked", click(a, ".ob-pop .ob-c[title='#ff0000']") == "ok")
    ok("red in the document", a.wait("(window.officeTest.states['.uno:Color'] || {}).v === 16711680", 10), state_of(a, ".uno:Color"))
    ok("the palette closed", a.js("!document.querySelector('.ob-pop')"))
    ok("centred: clicked", click(a, "#officebar button[aria-label='center']") == "ok")
    ok("centred in the document", a.wait("(window.officeTest.states['.uno:CenterPara'] || {}).v === true && (window.officeTest.states['.uno:LeftPara'] || {}).v === false", 10))
    para = ev(a, "(() => { const p = plain(doc.getText().createEnumeration().nextElement()); return { style: plain(p.getPropertyValue('ParaStyleName')), adjust: plain(p.getPropertyValue('ParaAdjust')) }; })()")
    step("the first paragraph:", para)
    ok("the document has it all", para.get("style") == "Heading 1", para)
    # the keyboard stays with the document
    ok("the document keeps the keyboard", a.js("document.activeElement && document.activeElement.id") == "qtcanvas", a.js("document.activeElement && (document.activeElement.id || document.activeElement.className)"))
    z0 = text_of(a, "#zoom-v")
    click(a, "#zoom-in")
    ok("zoom in", a.wait(f"document.getElementById('zoom-v').textContent !== {json.dumps(z0)}", 10), text_of(a, "#zoom-v"))
    # a picture from this device (the bar's button opens a file picker; the same after it)
    a.js(f"(() => {{ const b = atob({json.dumps(PNG)}); const u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); FS.writeFile('/tmp/office/picture-t.png', u); return 1; }})()")
    r = a.js("window.officeTest.ask('picture', { path: '/tmp/office/picture-t.png' })")
    time.sleep(1)
    ok("a picture inserted", r.get("ok") and ev(a, "plain(doc.getGraphicObjects()).getCount()") == 1, [r, ev(a, "plain(doc.getGraphicObjects()).getCount()")])
    # LibreOffice's menus on asking, and away again
    click(a, "#officebar button[aria-label^=\"LibreOffice's own menus\"]")
    ok("its menus on asking", a.wait("document.querySelector(\"#officebar button[aria-label^=\\\"LibreOffice's own menus\\\"]\").classList.contains('on')", 5) and ev(a, LM) == {"visible": True, "menubar": True}, ev(a, LM))
    click(a, "#officebar button[aria-label^=\"LibreOffice's own menus\"]")
    ok("and away again", a.wait("!document.querySelector(\"#officebar button[aria-label^=\\\"LibreOffice's own menus\\\"]\").classList.contains('on')", 5) and ev(a, LM) == {"visible": False, "menubar": False}, ev(a, LM))
    step("find and replace:", state_of(a, ".uno:SearchDialog"))
    # comments: one made in LibreOffice, the panel lists it, an answer and resolve from it
    ev(a, r"""(() => { const t = doc.getText(); const c = t.createTextCursor(); c.gotoStart(false); c.goRight(5, true);
      const f = plain(doc.createInstance('com.sun.star.text.textfield.Annotation')); f.setPropertyValue('Author', 'Someone Else'); f.setPropertyValue('Content', 'is this right?');
      t.insertTextContent(c, f, true); return 1; })()""")
    click(a, "#officebar button[aria-label^='comments']")
    ok("the panel opens", a.wait("!document.getElementById('side').hidden && document.querySelectorAll('#side .side-card').length === 1", 10), a.js("document.getElementById('side-body').innerText"))
    ok("it lists the comment", "is this right?" in a.js("document.getElementById('side-body').innerText"))
    geom2 = ev(a, GEOM)
    ok("LibreOffice's window is narrower beside it", isinstance(geom2, dict) and geom2["frame"][2] < geom["frame"][2], [geom, geom2])
    a.js("(() => { const t = document.querySelector('#side .side-act textarea'); t.value = 'yes it is'; document.querySelector('#side .side-act button').click(); return 1; })()")
    ok("the answer is in the panel", a.wait("document.getElementById('side-body').innerText.includes('yes it is')", 10))
    ans = ev(a, "(() => { const l = OC.list(doc, 'text').comments; return l.map(c => [c.author, c.text, !!c.parent]); })()")
    ok("and in the document, an answer", any(x[1] == "yes it is" and x[2] for x in ans), ans)
    click(a, "#side .side-act button:last-child")
    ok("resolved: out of the list", a.wait("document.querySelectorAll('#side .side-card').length === 0 && document.getElementById('side-body').innerText.includes('resolved (1)')", 10), a.js("document.getElementById('side-body').innerText"))
    ok("resolved in the document", all(c for c in ev(a, "OC.list(doc, 'text').comments.map(c => c.resolved)")))
    a.screenshot("/var/tmp/r33-text.png")
    ok("saved", settle(a, 30))

    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    ok("the panel stays open (kept)", a.js("!document.getElementById('side').hidden"))
    ok("a sheet's bar", a.js("!!document.querySelector(\"#officebar button[aria-label='sum']\") && !document.querySelector('#officebar .ob-style')"))
    ok("where: the sheet", a.wait("document.getElementById('where').textContent === 'Sheet 1 of 1'", 10), text_of(a, "#where"))
    ev(a, "(() => { const s = plain(doc.getCurrentController().getActiveSheet()); s.getCellRangeByName('D1').setValue(2); s.getCellRangeByName('D2').setValue(3); doc.getCurrentController().select(s.getCellRangeByName('D1:D2')); return 1; })()")
    ok("the sum in the status bar", a.wait("document.getElementById('count').textContent.includes('Sum: 5')", 10), text_of(a, "#count"))
    ok("merge offered for a range", a.wait("!document.querySelector(\"#officebar button[aria-label='merge and center cells']\").disabled", 5))
    click(a, "#officebar button[aria-label='percent']")
    ok("percent in the document", a.wait("(window.officeTest.states['.uno:NumberFormatPercent'] || {}).v === true", 10), state_of(a, ".uno:NumberFormatPercent"))
    ok("the cell shows it", ev(a, "plain(doc.getCurrentController().getActiveSheet()).getCellRangeByName('D1').getString()") == "200.00%", ev(a, "plain(doc.getCurrentController().getActiveSheet()).getCellRangeByName('D1').getString()"))
    ev(a, "(() => { const s = plain(doc.getCurrentController().getActiveSheet()); doc.getCurrentController().select(s.getCellRangeByName('D1')); return 1; })()")
    ok("insert a row above", click(a, "#officebar button[aria-label='insert a row above']") == "ok")
    time.sleep(1)
    ok("the row is in", ev(a, "plain(doc.getCurrentController().getActiveSheet()).getCellRangeByName('D2').getValue()") == 2, ev(a, "plain(doc.getCurrentController().getActiveSheet()).getCellRangeByName('D2').getValue()"))
    ok("saved", settle(a, 30))

    step("A opens p.odp:", open_office(a, "p.odp"), "s")
    ok("a presentation's bar", a.js("!!document.querySelector(\"#officebar button[aria-label='new slide']\")"))
    ok("where: the slide", a.wait("document.getElementById('where').textContent === 'Slide 1 of 1'", 10), text_of(a, "#where"))
    click(a, "#officebar button[aria-label='new slide']")
    ok("a new slide", a.wait("document.getElementById('where').textContent === 'Slide 2 of 2'", 10), text_of(a, "#where"))
    ok("delete offered now", a.wait("!document.querySelector(\"#officebar button[aria-label='delete the slide']\").disabled", 5))
    ok("saved", settle(a, 30))
    a.js("localStorage.removeItem('osada.office.side'), 1")


# a screenshot's pixels along lines: runs of one colour [from, length, '#rrggbb'] (Round 33, LibreOffice's look)
RUNS = r"""(async (b64, lines) => {
  const bin = atob(b64); const u = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
  const bm = await createImageBitmap(new Blob([u], { type: 'image/png' }));
  const c = new OffscreenCanvas(bm.width, bm.height); const g = c.getContext('2d'); g.drawImage(bm, 0, 0);
  const d = g.getImageData(0, 0, bm.width, bm.height).data, W = bm.width, H = bm.height;
  const px = (x, y) => { const i = (y * W + x) * 4; return '#' + [d[i], d[i + 1], d[i + 2]].map(v => v.toString(16).padStart(2, '0')).join(''); };
  const out = { size: [W, H] };
  for (const [name, dir, at, from, to] of lines) {
    const runs = []; let cur = null;
    for (let k = from; k < to; k++) {
      const col = dir === 'h' ? px(k, at) : px(at, k);
      if (cur && cur[2] === col) cur[1]++; else { cur = [k, 1, col]; runs.push(cur); }
    }
    out[name] = runs.length > 90 ? runs.slice(0, 90).concat([['…', runs.length]]) : runs;
  }
  return out;
})"""


def runs(b, label, lines):
    d = b.cmd('Page.captureScreenshot', True, format='png')['data']
    r = b.js(RUNS + "(" + json.dumps(d) + ", " + json.dumps(lines) + ")")
    print("RUNS", label, json.dumps(r), flush=True)
    return r


def s_probelook():
    """LibreOffice's look, measured: Calc's grid (headers, lines, column width, row height), Writer's page"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1280, height=900, deviceScaleFactor=1, mobile=False)
    names = ["look.ods", "t.odt"]
    if os.environ.get("LOOK_DAY"):
        a.js("localStorage.setItem('x11.theme', JSON.stringify({theme: 'day', accent: '#3b8a3e'})), 1")
        names = ["look.ods"]
    for nm in names:
        step(f"A opens {nm}:", open_office(a, nm), "s")
        time.sleep(3)
        r = a.js("(() => { const c = document.getElementById('qtcanvas').getBoundingClientRect(); return [c.left, c.top, c.width, c.height, devicePixelRatio]; })()")
        print("CANVAS", nm, r, flush=True)
        L, T, W, H = [int(v) for v in r[:4]]
        lines = []
        for x in [L + 5, L + 20, L + 120, L + W // 2]:
            lines.append([f"v{x - L}", "v", x, T, T + H])
        for y in [T + 10, T + 40, T + 60, T + 75, T + 90, T + 120, T + 200]:
            lines.append([f"h{y - T}", "h", y, L, L + W])
        runs(a, nm, lines)
        if nm.endswith('.ods'):
            print("SHEET", json.dumps(ev(a, """(() => { const s = plain(doc.getCurrentController().getActiveSheet()); const c = plain(s.getColumns().getByIndex(0)); const r = plain(s.getRows().getByIndex(0));
              const cell = plain(s.getCellRangeByName('A1')); return { colW: c.getPropertyValue('Width'), rowH: r.getPropertyValue('Height'), font: cell.getPropertyValue('CharFontName'), size: cell.getPropertyValue('CharHeight') }; })()""")), flush=True)
        else:
            print("TEXT", json.dumps(ev(a, """(() => { const t = doc.getText(); const c = plain(t.createTextCursor()); return { font: c.getPropertyValue('CharFontName'), size: c.getPropertyValue('CharHeight'), style: c.getPropertyValue('ParaStyleName') }; })()""")), flush=True)
        settle(a)


def quick(b, name, sel, secs=20):
    """osada's own editor of the file (Round 33: in the office's frame)"""
    b.load("/files/home/")
    b.wait("typeof navigate === 'function'", 20)
    b.js(f"window.editTest = {{}}; navigate({json.dumps('/edit/home/' + name)}), 1")
    return b.wait(f"!!document.querySelector({json.dumps(sel)}) && !!document.querySelector('.officebar')", secs)


def labels(b):
    return b.js("[...document.querySelectorAll('.officebar button, .officebar select')].filter(x => !x.hidden && !x.closest('[hidden]')).map(x => x.getAttribute('aria-label') || x.title)")


def quick_saved(b, secs=30):
    return b.wait("(() => { const t = document.querySelector('.editwin .titlebar .dirty'); return t && t.textContent === ''; })()", secs)


def raw(b, name):
    return http(b, "GET", f"/api/raw/home/{name}")[2].decode("utf-8", "replace")


SELECT_IN = r"""((sel, i) => { const el = document.querySelectorAll(sel)[i || 0]; document.querySelector('.rich-page').focus();
  const r = document.createRange(); r.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(r); return el.textContent; })"""


def s_quick():
    """osada's own editors (rtf, csv, txt, md) in the office's frame: its toolbar, LibreOffice's look"""
    rtf = r"{\rtf1\ansi\deff0{\fonttbl{\f0\froman Times New Roman;}}\f0\fs24 Hello world\par Second line\par}"
    for nm, data in {"q.rtf": rtf.encode(), "q.csv": b"name,count,note,,\napples,12,a long text that runs on over the empty cells,,\npears,7,x,,\nfigs,30,,,\n",
                     "q.txt": b"plain text\nsecond line\n", "q.md": b"# Title\n\nsome text\n"}.items():
        assert http(a, "PUT", f"/api/raw/home/{nm}", data)[0] in (200, 201), nm

    # ---- rtf: the document editor
    ok("rtf: osada's toolbar over the page", quick(a, "q.rtf", ".rich-page"))
    lab = labels(a)
    print("RTF BAR", json.dumps(lab), flush=True)
    ok("rtf: bold, italic, alignment, lists, colours, the style, font and size", all(any(l.startswith(x) for l in lab) for x in
       ["undo", "bold", "italic", "underline", "center", "bulleted list", "text colour", "highlighting", "paragraph style", "font", "size", "insert a table", "insert a picture"]))
    ok("rtf: nothing it has not (comments, LibreOffice's menus, page break)", not any(l.startswith(x) for l in lab for x in ["insert a comment", "LibreOffice's own menus", "page break", "comments:"]))
    ok("rtf: its own toolbar is gone", a.js("!document.querySelector('.rich-bar')"))
    ok("rtf: the font as the file says", a.js("document.querySelector('.officebar .ob-font').value") == "Times New Roman")
    ok("rtf: LibreOffice's fonts to choose from", all(f in a.js("[...document.querySelector('.officebar .ob-font').options].map(o => o.value)") for f in ["Liberation Serif", "Liberation Sans", "Carlito", "Caladea"]))
    geo = a.js("""(() => { const p = document.querySelector('.rich-page'), w = document.querySelector('.rich-wrap'), r = p.getBoundingClientRect(), cs = getComputedStyle(p);
      return { width: r.width, top: r.top - w.getBoundingClientRect().top, pad: cs.paddingLeft, bg: cs.backgroundColor, color: cs.color, wrapBg: getComputedStyle(w).backgroundColor, lh: cs.lineHeight }; })()""")
    print("RTF PAGE", json.dumps(geo), flush=True)
    ok("rtf: LibreOffice's page: 21 cm wide, 2 cm margins, black on white", abs(geo["width"] - 793.7) < 1.5 and geo["pad"].startswith("75.5") and geo["bg"] == "rgb(255, 255, 255)" and geo["color"] == "rgb(0, 0, 0)")
    a.js("document.fonts.ready.then(() => 1)")
    time.sleep(1)
    fonts = a.js("[...document.fonts].filter(f => f.status === 'loaded').map(f => f.family + ' ' + f.weight + ' ' + f.style)")
    got = a.js("performance.getEntriesByType('resource').map(e => e.name).filter(n => n.includes('soffice.data/'))")
    print("FONTS loaded", json.dumps(fonts), json.dumps(got), flush=True)
    ok("rtf: the page's font from LibreOffice's engine (or the device's own)", any(f.replace('"', '').startswith("Times New Roman 400 normal") for f in fonts))
    ok("rtf: none of the fonts osada's own look names (DejaVu)", not any("DejaVu" in f for f in fonts))
    # select the first paragraph, make it bold, a heading, red, 18 pt
    ok("rtf: a paragraph selected", a.js(SELECT_IN + "('.rich-page p', 0)") == "Hello world")
    ok("rtf: bold", click(a, ".officebar button[aria-label^='bold']") == "ok")
    time.sleep(0.3)
    ok("rtf: the bold button shows it", a.js("document.querySelector(\".officebar button[aria-label^='bold']\").classList.contains('on')"))
    a.js("(() => { const s = document.querySelector('.officebar .ob-size'); s.value = '18'; s.dispatchEvent(new Event('change')); return 1; })()")
    a.js("document.querySelector('.officebar .ob-split .ob-more').click(), 1")
    ok("rtf: the palette opens", a.wait("!!document.querySelector('.ob-pop .ob-c')", 5))
    click(a, ".ob-pop .ob-c[title='#ff0000']")
    a.js(SELECT_IN + "('.rich-page p', 1)")
    a.js("(() => { const s = document.querySelector('.officebar .ob-style'); s.value = 'Heading 1'; s.dispatchEvent(new Event('change')); return 1; })()")
    time.sleep(0.3)
    html = a.js("document.querySelector('.rich-page').innerHTML")
    print("RTF HTML", html[:600], flush=True)
    ok("rtf: bold, 18 pt, red, a heading in the page", "<b>" in html and "18pt" in html and ("#ff0000" in html or "rgb(255, 0, 0)" in html) and "<h1>" in html)
    ok("rtf: the style shows Heading 1", a.wait("document.querySelector('.officebar .ob-style').value === 'Heading 1'", 5))
    ok("rtf: saved by itself", quick_saved(a))
    f = raw(a, "q.rtf")
    print("RTF FILE", f[:700], flush=True)
    ok("rtf: the file has them (bold, 18 pt, red)", "\\b" in f and "\\fs36" in f and "\\red255\\green0\\blue0" in f)
    click(a, ".officebar button[aria-label^='undo']")
    time.sleep(0.3)
    ok("rtf: undo", "<h1>" not in a.js("document.querySelector('.rich-page').innerHTML"))
    quick_saved(a)

    # ---- who has it open: a second browser, the same person
    ok("rtf: alone, no one shown", a.js("document.querySelector('.editwin .present').hidden") is True)
    b2 = cdp.Browser()
    try:
        signin(b2)
        ok("rtf: B opens it too", quick(b2, "q.rtf", ".rich-page"))
        ok("rtf: A sees it open twice (as the office's page shows it)", a.wait("(() => { const p = document.querySelector('.editwin .present'); return !p.hidden && p.textContent.includes('×2'); })()", 25))
        print("WHO", json.dumps(a.js("window.editTest.who")), flush=True)
        b2.load("/files/home/")
    finally:
        b2.close()

    # ---- csv: Calc's grid
    ok("csv: osada's toolbar over Calc's grid", quick(a, "q.csv", ".csv-host.calc .csv-body .r"))
    lab = labels(a)
    print("CSV BAR", json.dumps(lab), flush=True)
    ok("csv: rows, columns, sorting, undo; its own (header, filter, delimiter)", all(any(l.startswith(x) for l in lab) for x in
       ["undo", "insert a row above", "insert a column before", "delete the rows", "delete the columns", "sort ascending", "sort descending", "the first row holds column names", "delimiter used when saving"]))
    ok("csv: the filter box on the bar", a.js("!!document.querySelector('.officebar input.csv-filter')"))
    ok("csv: nothing a csv has not (bold, colours, merge, chart)", not any(l.startswith(x) for l in lab for x in ["bold", "text colour", "merge", "insert a chart", "font", "LibreOffice's own menus"]))
    g = a.js("""(() => { const rows = [...document.querySelectorAll('.csv-body .r')], c = rows[0].querySelectorAll('.c'), n = rows[0].querySelector('.n'), l = document.querySelector('.csv-head .r.hr');
      const cs = getComputedStyle(rows[1].querySelectorAll('.c')[1]);
      return { pitch: rows[1].getBoundingClientRect().top - rows[0].getBoundingClientRect().top, col: c[0].getBoundingClientRect().width, num: n.getBoundingClientRect().width,
        letters: l.getBoundingClientRect().height, font: cs.fontFamily, size: cs.fontSize, bg: cs.backgroundColor, color: cs.color, line: cs.borderRightColor,
        head: getComputedStyle(l.children[2]).backgroundColor, sel: getComputedStyle(l.children[1]).backgroundColor, ov: document.querySelectorAll('.csv-body .c.ov').length }; })()""")
    print("CSV GRID", json.dumps(g), flush=True)
    ok("csv: Calc's rows (17 px), columns (82 px), row numbers (44 px), letters (25 px)", g["pitch"] == 17 and g["col"] == 82 and g["num"] == 44 and g["letters"] == 25)
    ok("csv: 10 pt Liberation Sans, black on white, #ccc lines", "Liberation Sans" in g["font"] and g["size"].startswith("13.3") and g["bg"] == "rgb(255, 255, 255)" and g["color"] == "rgb(0, 0, 0)" and g["line"] == "rgb(204, 204, 204)")
    ok("csv: the headers as Calc's by night (osada's panel, 20 lighter), the selected one in the accent", g["head"] in ("rgb(52, 44, 36)", "color(srgb 0.203922 0.172549 0.141176)") and g["sel"] == "rgb(59, 138, 62)")
    ok("csv: text runs on over the empty cells", g["ov"] >= 1)
    ok("csv: the header toggle pressed (the first row is names)", a.js("document.querySelector(\".officebar button[aria-label^='the first row']\").classList.contains('on')"))
    ok("csv: undo off at first", a.js("document.querySelector(\".officebar button[aria-label^='undo']\").disabled") is True)
    ok("csv: sort descending", click(a, ".officebar button[aria-label='sort descending']") == "ok")
    time.sleep(0.3)
    ok("csv: undo on after it", a.js("document.querySelector(\".officebar button[aria-label^='undo']\").disabled") is False)
    ok("csv: saved by itself", quick_saved(a))
    f = raw(a, "q.csv")
    print("CSV FILE", json.dumps(f), flush=True)
    ok("csv: sorted, the names on top", f.splitlines()[:2] == ["name,count,note", "pears,7,x"])
    ok("csv: insert a row above", click(a, ".officebar button[aria-label='insert a row above']") == "ok")
    quick_saved(a)

    # the person's own default column width: on the bar, kept with the account
    COLW = "[...document.querySelectorAll('.csv-body .r')][1].querySelectorAll('.c')[1].getBoundingClientRect().width"
    ok("csv: the default column width on the bar, LibreOffice's", a.js("(document.querySelector('.officebar select.ob-colw') || {}).value") == "2.26")
    a.js("(() => { const s = document.querySelector('.officebar select.ob-colw'); s.value = '4'; s.dispatchEvent(new Event('change')); return 1; })()")
    time.sleep(0.5)
    ok("csv: 4 cm columns at once (145 px, as Calc draws 4 cm)", a.js(COLW) == 145)
    me = json.loads(http(a, "GET", "/api/me")[2])
    ok("csv: kept with the account", me.get("prefs", {}).get("csv_col_width") == 4)
    ok("csv: a width osada does not take is refused", http(a, "PUT", "/api/me/prefs", json.dumps({"name": "csv_col_width", "value": 99}).encode(), {"content-type": "application/json"})[0] == 400)
    ok("csv: nor a setting it does not know", http(a, "PUT", "/api/me/prefs", json.dumps({"name": "theme", "value": "day"}).encode(), {"content-type": "application/json"})[0] == 400)
    quick_saved(a)
    ok("csv: opened again: 4 cm", quick(a, "q.csv", ".csv-host.calc .csv-body .r") and a.js(COLW) == 145 and a.js("document.querySelector('.officebar select.ob-colw').value") == "4")
    a.js("(() => { const s = document.querySelector('.officebar select.ob-colw'); s.value = 'fit'; s.dispatchEvent(new Event('change')); return 1; })()")
    time.sleep(0.5)
    ws = a.js("[...[...document.querySelectorAll('.csv-body .r')][1].querySelectorAll('.c')].map(c => c.getBoundingClientRect().width)")
    print("CSV FIT", ws, flush=True)
    ok("csv: columns that fit what is in them", len(set(ws)) > 1)
    a.load("/settings")
    ok("settings: the same choice there, as the account has it", a.wait("(() => { const s = [...document.querySelectorAll('select')].find(x => x.getAttribute('aria-label') === 'default column width'); return s && s.value === 'fit'; })()", 15))
    ok("csv: back to LibreOffice's", http(a, "PUT", "/api/me/prefs", json.dumps({"name": "csv_col_width", "value": None}).encode(), {"content-type": "application/json"})[0] == 200
       and "csv_col_width" not in json.loads(http(a, "GET", "/api/me")[2]).get("prefs", {}))

    # ---- plain text: Writer's page
    ok("txt: osada's toolbar over a page", quick(a, "q.txt", ".md-split.office.txt textarea.src"))
    lab = labels(a)
    print("TXT BAR", json.dumps(lab), flush=True)
    ok("txt: undo, redo, wrap; nothing else", sorted(lab) == sorted([x for x in lab if x.startswith(("undo", "redo", "wrap"))]) and len(lab) == 3)
    t = a.js("(() => { const t = document.querySelector('textarea.src'), cs = getComputedStyle(t); return { w: t.getBoundingClientRect().width, font: cs.fontFamily, size: cs.fontSize, bg: cs.backgroundColor, pad: cs.paddingLeft }; })()")
    print("TXT PAGE", json.dumps(t), flush=True)
    ok("txt: LibreOffice's page, 10 pt Liberation Mono", abs(t["w"] - 793.7) < 1.5 and "Liberation Mono" in t["font"] and t["size"].startswith("13.3") and t["bg"] == "rgb(255, 255, 255)")
    ok("txt: wrap pressed", a.js("document.querySelector(\".officebar button[aria-label^='wrap']\").classList.contains('on')"))
    click(a, ".officebar button[aria-label^='wrap']")
    ok("txt: wrap off", a.js("document.querySelector('textarea.src').classList.contains('nowrap') && !document.querySelector(\".officebar button[aria-label^='wrap']\").classList.contains('on')"))
    click(a, ".officebar button[aria-label^='wrap']")

    # ---- markdown
    ok("md: osada's toolbar", quick(a, "q.md", ".md-split.office.md textarea.src"))
    lab = labels(a)
    print("MD BAR", json.dumps(lab), flush=True)
    a.js("(() => { const t = document.querySelector('textarea.src'); t.focus(); const i = t.value.indexOf('some'); t.setSelectionRange(i, i + 4); return 1; })()")
    click(a, ".officebar button[aria-label^='bold']")
    a.js("(() => { const s = document.querySelector('.officebar .ob-style'); s.value = 'Heading 2'; s.dispatchEvent(new Event('change')); return 1; })()")
    v = a.js("document.querySelector('textarea.src').value")
    print("MD TEXT", json.dumps(v), flush=True)
    ok("md: bold and a heading, as markdown", "## **some** text" in v)
    a.js("(() => { const t = document.querySelector('textarea.src'); t.focus(); t.setSelectionRange(2, 2); t.dispatchEvent(new Event('click')); return 1; })()")
    ok("md: the style of the line on the bar", a.wait("document.querySelector('.officebar .ob-style').value === 'Heading 1'", 5))
    click(a, ".officebar button[aria-label='preview']")
    ok("md: preview", a.js("document.querySelector('.md-split').classList.contains('mode-preview') && document.querySelector(\".officebar button[aria-label='preview']\").classList.contains('on')"))
    click(a, ".officebar button[aria-label='split']")
    ok("md: saved by itself", quick_saved(a))
    ok("md: the file", "## **some** text" in raw(a, "q.md"))
    errs = [e for e in a.errors if "favicon" not in e and "401" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
    ok("no page errors", not errs)
    if errs:
        print("ERRORS", json.dumps(errs[:10]), flush=True)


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


def s_probedip():
    """LibreOffice in an iframe of osada's files app (not isolated) with Document-Isolation-Policy"""
    ov = a.js("fetch('/api/admin/overview', {headers: {'x-shelf': '1'}}).then(r => r.json())")
    p = ov["placement"]
    p["modules"]["zetaoffice"]["site"]["headers"]["Document-Isolation-Policy"] = os.environ.get("DIP", "isolate-and-credentialless")
    st2 = a.js(f"fetch('/api/admin/placement', {{method: 'POST', headers: {{'content-type': 'application/json', 'x-shelf': '1'}}, body: {json.dumps(json.dumps(p))}}}).then(r => r.status)")
    step("placement with DIP:", st2)
    time.sleep(1)
    site = "/root/t-office28/home/node/web/zetaoffice/"
    open(site + "dip.js", "w").write("parent.postMessage({coi: self.crossOriginIsolated, sab: typeof SharedArrayBuffer}, '*');")
    open(site + "dip.html", "w").write('<!DOCTYPE html><html><body>dip<script src="dip.js"></script></body></html>')
    print("HEADERS", http(a, "GET", "/web/zetaoffice/dip.html")[0], flush=True)
    a.load("/files/home/")
    a.wait("typeof navigate === 'function'", 20)
    print("TOP isolated", a.js("self.crossOriginIsolated"), flush=True)
    r = a.js("""new Promise(res => { addEventListener('message', e => res(e.data), { once: true });
      const f = document.createElement('iframe'); f.src = '/web/zetaoffice/dip.html'; document.body.append(f); setTimeout(() => res('timeout'), 8000); })""")
    print("IFRAME dip.html", json.dumps(r), flush=True)
    # the office in an iframe: attach to it (its own process) and wait for LibreOffice
    b = a
    b.cmd("Target.setAutoAttach", True, autoAttach=True, waitForDebuggerOnStart=False, flatten=True)
    t0 = time.time()
    b.js("""(() => { const f = document.createElement('iframe'); f.id = 'bg'; f.style.cssText = 'position:fixed;left:0;top:0;width:1200px;height:800px;opacity:0.01;pointer-events:none';
      f.src = '/web/zetaoffice/?' + new URLSearchParams({ loc: 'home', path: 't.odt', ro: '1' }) + '#test'; document.body.append(f); return 1; })()""")
    sid = None
    end = time.time() + 30
    while time.time() < end and not sid:
        for m in b.events:
            if m.get('method') == 'Target.attachedToTarget' and m['params']['targetInfo'].get('type') == 'iframe':
                try:
                    if 'zetaoffice/?' in str(js_in(b, m['params']['sessionId'], 'location.href')):
                        sid = m['params']['sessionId']
                except Exception:
                    pass
        if not sid:
            try:
                b.js("1")
            except Exception:
                pass
            time.sleep(0.3)
    print("IFRAME target", sid, [m['params']['targetInfo'].get('url') for m in b.events if m.get('method') == 'Target.attachedToTarget'], flush=True)
    if not sid:
        print("IFRAME office: no own target; same process?", b.js("(() => { try { return document.getElementById('bg').contentWindow.crossOriginIsolated; } catch (e) { return 'EXC ' + e; } })()"), flush=True)
        return
    cmd_in(b, sid, 'Runtime.enable')
    ready = None
    while time.time() - t0 < 120:
        v = js_in(b, sid, "JSON.stringify({coi: self.crossOriginIsolated, ready: !!(window.officeTest && window.officeTest.state.ready), state: window.officeTest ? window.officeTest.state : null, msg: (document.getElementById('msg') || {}).textContent, load: (document.getElementById('loading-text') || {}).textContent})")
        if isinstance(v, str) and '"ready":true' in v:
            ready = round(time.time() - t0, 1)
            print("IFRAME office ready", ready, "s", v[:400], flush=True)
            break
        time.sleep(1)
    else:
        print("IFRAME office not ready", v, flush=True)
    print("IFRAME rendition?", json.dumps(js_in(b, sid, "JSON.stringify(window.officeTest ? window.officeTest.renditions : null)"))[:300], flush=True)
    time.sleep(12)
    print("IFRAME rendition after 12 s", json.dumps(js_in(b, sid, "JSON.stringify(window.officeTest ? window.officeTest.renditions : null)"))[:300], flush=True)
    print("parent still responsive", b.js("1 + 1"), flush=True)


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


def s_behind():
    """Round 34: LibreOffice behind the file's view: the light reader at once for a file with no view,
    the view made behind it, edit at once (in place), back, leave; a file with a view: edit at once"""
    a.cmd("Target.setAutoAttach", True, autoAttach=True, waitForDebuggerOnStart=False, flatten=True)
    body = "".join(f"<text:p>behind {i}: the quick brown fox jumps over the lazy dog</text:p>" for i in range(30))
    assert http(a, "PUT", "/api/raw/home/b.odt", odf("application/vnd.oasis.opendocument.text", f"<office:text>{body}</office:text>"))[0] in (200, 201)
    a.load("/files/home/")
    a.wait("typeof navigate === 'function'", 20)
    a.js("sessionStorage.setItem('office.test', '1'); localStorage.removeItem('osada.behind'); localStorage.setItem('osada.officeFirst', 'off'); 1")
    t0 = time.time()
    a.js("navigate('/view/home/b.odt'), 1")
    ok("no view yet: osada's light reader at once", a.wait("!!document.querySelector('.ov-lit .ov-light-note') && !!document.querySelector('.ov-light .rich-page, .ov-light p')", 10))
    t_light = round(time.time() - t0, 2)
    print("DEVICE", json.dumps(a.js("({fine: matchMedia('(pointer: fine)').matches, coarse: matchMedia('(pointer: coarse)').matches, none: matchMedia('(pointer: none)').matches, anyFine: matchMedia('(any-pointer: fine)').matches, narrow: matchMedia('(max-width: 760px)').matches, mem: navigator.deviceMemory, note: document.querySelector('.ov-light-note').textContent, frame: sessionStorage.getItem('osada.frame'), office: S.me.office})")), flush=True)
    ok("... LibreOffice opening behind it (a frame of the page)", a.wait("!!document.querySelector('iframe.office-frame:not(.shown)')", 5))
    sid = frame_sid(a)
    ok("... the frame in a process of its own, isolated", sid is not None and in_frame(a, sid, "self.crossOriginIsolated", 10) is True)
    t_ready = in_frame(a, sid, "window.officeTest && window.officeTest.state.ready ? performance.now() : 0", 120)
    t_r = round(time.time() - t0, 1)
    ok("... ready behind the view, out of sight", bool(t_ready) and a.js("document.querySelector('iframe.office-frame').classList.contains('shown')") is False)
    ok("... the page keeps the keys (the frame took no focus)", a.js("document.activeElement === null || document.activeElement.tagName !== 'IFRAME'"))
    ok("... its LibreOffice made the view; the page shows it in place of the light reader", a.wait("!document.querySelector('.ov-lit') && !!document.querySelector('.ov-content canvas, .ov-content .pdf-page, .ov-content .pv-page')", 60))
    t_view = round(time.time() - t0, 1)
    print("TIMES light", t_light, "s; LibreOffice ready", t_r, "s; view", t_view, "s", flush=True)
    ok("... looking: the frame has no edit of its own (the page's look is the person's)", in_frame(a, sid, "JSON.stringify([window.officeTest.readOnly, window.officeTest.editId])", 5) == "[true,null]")
    # edit: at once, in place
    t1 = time.time()
    a.js("[...document.querySelectorAll('.viewwin .titlebar button')].find(x => x.textContent === 'edit').click(), 1")
    ok("edit: the frame over the page", a.wait("document.querySelector('iframe.office-frame').classList.contains('shown')", 5))
    ok("edit: LibreOffice editing, in place", in_frame(a, sid, "window.officeTest.readOnly === false && !!window.officeTest.editId", 30))
    t_edit = round(time.time() - t1, 2)
    print("TIMES edit", t_edit, "s", flush=True)
    ok("edit: in under 4 s (no LibreOffice started)", t_edit < 4)
    ok("edit: the bar's buttons (bold)", in_frame(a, sid, "!!document.querySelector(\"#officebar button[aria-label^='bold']\")", 10))
    js_in(a, sid, "window.officeTest.ask('eval', { code: \"doc.getText().getEnd().setString(' edited behind'), 1\" }).then(() => window.officeTest.touch())")
    ok("edit: saved by itself into the file", wait_for(lambda: b"edited behind" in zipfile.ZipFile(io.BytesIO(http(a, "GET", "/api/raw/home/b.odt")[2])).read("content.xml"), 60))
    ok("edit: the page knows nothing is waiting to be saved", a.wait("!(S.page.dirty && S.page.dirty())", 20))
    # back: the view again, LibreOffice still behind it
    a.js("history.back(), 1")
    ok("back: the view (the frame out of sight)", a.wait("!document.querySelector('iframe.office-frame').classList.contains('shown')", 5))
    ok("back: still on the file's page", a.js("location.pathname") == "/view/home/b.odt")
    # leaving: the frame goes with the page
    a.js("navigate('/files/home/'), 1")
    ok("leave: the frame out of sight, finishing", a.js("[...document.querySelectorAll('iframe.office-frame')].every(f => !f.classList.contains('shown'))"))
    ok("leave: the view of the edit made out of sight", wait_for(lambda: "pdf" in json.loads(http(a, "GET", "/api/rendition/home/b.odt")[2]).get("parts", []), 25))
    ok("leave: the tab's LibreOffice waits for the next page (one frame)", a.js("document.querySelectorAll('iframe.office-frame').length") == 1)
    # a file with a view: LibreOffice behind it after a moment; edit at once
    t0 = time.time()
    a.js("navigate('/view/home/b.odt'), 1")
    ok("with a view: shown at once", a.wait("!!document.querySelector('.ov-content canvas, .ov-content .pdf-page, .ov-content .pv-page') && !document.querySelector('.ov-lit')", 15))
    print("TIMES view", round(time.time() - t0, 2), "s", flush=True)
    ok("with a view: LibreOffice behind it after a moment", a.wait("!!document.querySelector('iframe.office-frame')", 8))
    sid2 = frame_sid(a)
    ok("with a view: ready behind", sid2 is not None and bool(in_frame(a, sid2, "window.officeTest && window.officeTest.state.ready", 120)))
    t1 = time.time()
    a.js("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'e', bubbles: true })), 1")
    ok("with a view: e edits, in place", in_frame(a, sid2, "window.officeTest.readOnly === false && !!window.officeTest.editId", 30))
    print("TIMES edit (e)", round(time.time() - t1, 2), "s", flush=True)
    js_in(a, sid2, "document.getElementById('close').click(), 1")
    ok("close in the office: back to the folder, the frame out of sight", a.wait("location.pathname === '/files/home/' && ![...document.querySelectorAll('iframe.office-frame')].some(f => f.classList.contains('shown'))", 20))
    # turned off (or a phone): the light reader, and the office's page on asking
    assert http(a, "PUT", "/api/raw/home/c.odt", odf("application/vnd.oasis.opendocument.text", "<office:text><text:p>no frame here</text:p></office:text>"))[0] in (200, 201)
    a.js("localStorage.setItem('osada.behind', 'off'); navigate('/view/home/c.odt'), 1")
    ok("off: the light reader, LibreOffice not asked", a.wait("!!document.querySelector('.ov-lit .ov-light-note')", 10) and a.js("![...document.querySelectorAll('iframe.office-frame')].some(f => f.classList.contains('shown'))"))
    ok("off: the office's page on asking", a.js("!!document.querySelector('.ov-light-note .ov-light-go')"))
    a.js("localStorage.removeItem('osada.behind'); localStorage.setItem('osada.officeFirst', 'off'); navigate('/files/home/'), 1")
    time.sleep(1)
    errs = [e for e in a.errors if "favicon" not in e and "401" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
    ok("no page errors", not errs)
    if errs:
        print("ERRORS", json.dumps(errs[:10]), flush=True)


def s_onetab():
    """Round 34: one LibreOffice a tab: the next file opens in it (no new start), an edit is finished
    out of sight and the same LibreOffice goes on, the folder's views made with it too"""
    a.cmd("Target.setAutoAttach", True, autoAttach=True, waitForDebuggerOnStart=False, flatten=True)
    body = "".join(f"<text:p>one tab {i}: the quick brown fox</text:p>" for i in range(20))
    for nm, data in {"o1.odt": odf("application/vnd.oasis.opendocument.text", f"<office:text>{body}</office:text>"), "o2.ods": ods([["k", "v"], ["one", "1"]])}.items():
        assert http(a, "PUT", f"/api/raw/home/{nm}", data)[0] in (200, 201), nm
    a.load("/files/home/")
    a.wait("typeof navigate === 'function'", 20)
    a.js("sessionStorage.setItem('office.test', '1'); localStorage.removeItem('osada.behind'); localStorage.setItem('osada.officeFirst', 'off'); navigate('/view/home/o1.odt'), 1")
    sid = frame_sid(a)
    ok("o1: LibreOffice behind it", sid is not None and in_frame(a, sid, "window.officeTest && window.officeTest.state.ready && window.officeTest.file === '/o1.odt'", 120))
    a.js("document.querySelector('iframe.office-frame').dataset.mark = 'first'; 1")
    ok("o1: its view", a.wait("!!document.querySelector('.pdf-page canvas') && !document.querySelector('.ov-lit')", 40))
    t0 = time.time()
    a.js("navigate('/view/home/o2.ods'), 1")
    ok("o2: the same LibreOffice (one frame, the same)", a.wait("document.querySelectorAll('iframe.office-frame').length === 1 && document.querySelector('iframe.office-frame').dataset.mark === 'first'", 5))
    ok("o2: open in it", in_frame(a, sid, "window.officeTest.state.ready && window.officeTest.file === '/o2.ods' && window.officeTest.state.kind === 'sheet'", 30))
    t_o2 = round(time.time() - t0, 2)
    print("TIMES o2 ready in the same LibreOffice", t_o2, "s", flush=True)
    ok("o2: in under 5 s (no new start)", t_o2 < 5)
    ok("o2: its view (made by it)", a.wait("(document.querySelector('.sv-grid td[data-cell=\"A2\"]') || {}).textContent === 'one'", 40))
    t1 = time.time()
    a.js("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'e', bubbles: true })), 1")
    ok("o2: e edits, in place", in_frame(a, sid, "window.officeTest.readOnly === false && !!window.officeTest.editId", 30))
    print("TIMES o2 edit", round(time.time() - t1, 2), "s", flush=True)
    js_in(a, sid, "window.officeTest.ask('eval', { code: \"(() => { const s = plain(doc.getSheets().getByIndex(0)); s.getCellRangeByName('B3').setString('edited'); return 1; })()\" }).then(() => window.officeTest.touch())")
    a.js("history.back(), 1")
    a.wait("!document.querySelector('iframe.office-frame.shown')", 5)
    a.js("navigate('/files/home/'), 1")
    ok("o2: the edit saved after leaving", wait_for(lambda: b"edited" in zipfile.ZipFile(io.BytesIO(http(a, "GET", "/api/raw/home/o2.ods")[2])).read("content.xml"), 40))
    ok("o2: and its view made", wait_for(lambda: "html" in json.loads(http(a, "GET", "/api/rendition/home/o2.ods")[2]).get("parts", []), 30))
    ok("the same LibreOffice waits (one frame)", a.js("document.querySelectorAll('iframe.office-frame').length === 1 && document.querySelector('iframe.office-frame').dataset.mark === 'first'"))
    t2 = time.time()
    a.js("navigate('/view/home/o1.odt'), 1")
    ok("o1 again: in the same LibreOffice", in_frame(a, sid, "window.officeTest.state.ready && window.officeTest.file === '/o1.odt' && window.officeTest.readOnly === true && !window.officeTest.editId", 30))
    print("TIMES o1 again ready", round(time.time() - t2, 2), "s (1.5 s of it waiting for the person to stay)", flush=True)
    a.js("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'e', bubbles: true })), 1")
    ok("o1 again: e edits", in_frame(a, sid, "window.officeTest.readOnly === false && !!window.officeTest.editId", 30))
    js_in(a, sid, "document.getElementById('close').click(), 1")
    ok("o1: closed, back to the folder", a.wait("location.pathname === '/files/home/' && !document.querySelector('iframe.office-frame.shown')", 20))
    # the folder's views: with the same LibreOffice
    assert http(a, "PUT", "/api/raw/home/o3.odt", odf("application/vnd.oasis.opendocument.text", "<office:text><text:p>a third</text:p></office:text>"))[0] in (200, 201)
    a.js("window.viewsTest = { made: [] }; S.page.onUploaded && S.page.onUploaded('home', '/o3.odt'), 1")
    made = a.wait("window.viewsTest.made.find(m => m.path === '/o3.odt') || null", 60)
    ok("the folder's views made with the same LibreOffice", bool(made) and made.get("status") == 200 and a.js("document.querySelectorAll('iframe.office-frame').length === 1 && document.querySelector('iframe.office-frame').dataset.mark === 'first'"), json.dumps(made))
    errs = [e for e in a.errors if "favicon" not in e and "401" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
    ok("no page errors", not errs)
    if errs:
        print("ERRORS", json.dumps(errs[:10]), flush=True)


def cell_of(b, addr):
    return ev(b, f"(() => {{ const s = plain(doc.getSheets().getByIndex(0)); return plain(s.getCellRangeByName('{addr}')).getString(); }})()")


def enter(b, addr, text):
    return ev(b, f"(() => {{ uno('.uno:GoToCell', [['ToPoint', '{addr}']]); uno('.uno:EnterString', [['StringName', {json.dumps(text)}]]); return 1; }})()")


def s_cells():
    """Round 35: live cells: two offices on one sheet; what one types is in the other's at once; a
    cell both change at once: the later in both, a clash said in each"""
    assert http(a, "PUT", "/api/raw/home/live.ods", ods([["name", "count"], ["apples", "12"], ["pears", "7"]]))[0] in (200, 201)
    b2 = cdp.Browser()
    try:
        signin(b2)
        step("A opens live.ods:", open_office(a, "live.ods"), "s")
        step("B opens live.ods:", open_office(b2, "live.ods"), "s")
        time.sleep(2)
        t0 = time.time()
        enter(a, "B2", "15")
        got = b2.wait("window.officeTest.cellsIn.length > 0", 10)
        ok("A types into B2: in B's at once", bool(got) and wait_for(lambda: cell_of(b2, "B2") == "15", 5))
        print("TIMES live cell", round(time.time() - t0, 2), "s", flush=True)
        ok("... not a change of B's (B has nothing to save)", b2.js("window.officeTest.state.modified") is False)
        enter(b2, "A4", "figs")
        ok("B types into A4: in A's", wait_for(lambda: cell_of(a, "A4") == "figs", 10))
        enter(a, "B4", "=B2+B3")
        ok("a formula: in B's, worked out there", wait_for(lambda: cell_of(b2, "B4") == "22", 10))
        # one after the other (B saw A's): no clash
        enter(a, "B3", "8")
        ok("A changes B3: in B's", wait_for(lambda: cell_of(b2, "B3") == "8", 10))
        enter(b2, "B3", "9")
        ok("B changes it after: in A's", wait_for(lambda: cell_of(a, "B3") == "9", 10))
        ok("... one after the other: no clash", a.js("window.officeTest.clashes.length") == 0 and b2.js("window.officeTest.clashes.length") == 0)
        # both at once
        a.js("1"); b2.js("1")
        ev(a, "(globalThis.__go = 1, 1)")
        ra = a.js("window.officeTest.ask('eval', { code: \"(() => { uno('.uno:GoToCell', [['ToPoint', 'C2']]); uno('.uno:EnterString', [['StringName', 'from A']]); return 1; })()\" }).then(() => 1)")
        rb = b2.js("window.officeTest.ask('eval', { code: \"(() => { uno('.uno:GoToCell', [['ToPoint', 'C2']]); uno('.uno:EnterString', [['StringName', 'from B']]); return 1; })()\" }).then(() => 1)")
        time.sleep(3)
        va, vb = cell_of(a, "C2"), cell_of(b2, "C2")
        print("CLASH C2", va, vb, json.dumps(a.js("window.officeTest.clashes")), json.dumps(b2.js("window.officeTest.clashes")), flush=True)
        for nm, br in (("A", a), ("B", b2)):
            print("CELLS", nm, json.dumps(br.js("({ out: window.officeTest.cellsOut.slice(-3), in: window.officeTest.cellsIn.slice(-3), log: window.officeTest.log.filter(l => l.includes('cells')).slice(-6) })")), flush=True)
        ok("a cell both changed: the same in both", va == vb and va in ("from A", "from B"))
        ok("... a clash said", len(a.js("window.officeTest.clashes")) + len(b2.js("window.officeTest.clashes")) >= 1)
        red = "(() => { const c = document.getElementById('clash'); return !!c && !c.hidden && c.classList.contains('bad'); })()"
        ok("... red in the status bar", a.js(red) or b2.js(red))
        side = a if a.js(red) else b2
        side.js("document.getElementById('clash').click(), 1")
        time.sleep(0.5)
        ok("... a click goes to the cell", ev(side, "(() => { const s = doc.getCurrentController().getSelection(); return plain(s).getRangeAddress().StartColumn === 2 && plain(s).getRangeAddress().StartRow === 1; })()") is True)
        # the file: saved by both, merged: what both see
        settle(a, 40)
        settle(b2, 40)
        time.sleep(6)
        settle(a, 40)
        settle(b2, 40)
        x = zipfile.ZipFile(io.BytesIO(http(a, "GET", "/api/raw/home/live.ods")[2])).read("content.xml").decode()
        ok("the file has them all", all(t in x for t in ["figs", va, ">15<"]), x[-600:])
        b2.load("/files/home/")
    finally:
        b2.close()
    settle(a, 30)


def s_views():
    """Round 34: views made behind a folder for its office files that have none"""
    odp = http(a, "GET", "/api/raw/home/p.odp")[2]
    body = "".join(f"<text:p>views {i}: the quick brown fox</text:p>" for i in range(20))
    files = {"v1.odt": odf("application/vnd.oasis.opendocument.text", f"<office:text>{body}</office:text>"),
             "v2.ods": ods([["name", "count"], ["apples", "12"]]), "v3.odp": odp, "notes.txt": b"not an office file"}
    for nm, data in files.items():
        assert http(a, "PUT", f"/api/raw/home/views/{nm}?mkdirs=1", data)[0] in (200, 201), nm
    miss = json.loads(http(a, "GET", "/api/renditions/missing/home/views")[2])
    print("MISSING", json.dumps(miss), flush=True)
    ok("the folder's office files without a view listed (not the text)", sorted(f["name"] for f in miss["files"]) == ["v1.odt", "v2.ods", "v3.odp"])
    a.load("/files/home/")
    a.wait("typeof navigate === 'function'", 20)
    a.js("localStorage.removeItem('osada.behind'); localStorage.setItem('osada.officeFirst', 'off'); window.viewsTest = { made: [] }; navigate('/files/home/views/'), 1")
    t0 = time.time()
    ok("a LibreOffice behind the folder, out of sight", a.wait("!!document.querySelector('iframe.office-frame:not(.shown)')", 10))
    made = a.wait("window.viewsTest.made.length >= 3 ? window.viewsTest.made : null", 180)
    print("MADE", json.dumps(made), round(time.time() - t0, 1), "s", flush=True)
    ok("their views made one after another", bool(made) and all(m.get("status") == 200 for m in made))
    ok("none missing now", json.loads(http(a, "GET", "/api/renditions/missing/home/views")[2])["files"] == [])
    ok("the views have their comments' part", all("json" in json.loads(http(a, "GET", f"/api/rendition/home/views/{n}")[2])["parts"] for n in ["v1.odt", "v2.ods", "v3.odp"]))
    ok("the page keeps the keys", a.js("document.activeElement === null || document.activeElement.tagName !== 'IFRAME'"))
    t1 = time.time()
    a.js("navigate('/view/home/views/v1.odt'), 1")
    ok("leaving the folder: the tab's LibreOffice out of sight (one)", a.js("document.querySelectorAll('iframe.office-frame').length === 1 && !document.querySelector('iframe.office-frame.shown')"))
    ok("a file of it opens at once (its view)", a.wait("!!document.querySelector('.pdf-page canvas') && !document.querySelector('.ov-lit')", 15))
    print("TIMES v1 view", round(time.time() - t1, 2), "s", flush=True)
    a.js("navigate('/view/home/views/v2.ods'), 1")
    ok("the sheet too (its grid)", a.wait("(document.querySelector('.sv-grid td[data-cell=\"A2\"]') || {}).textContent === 'apples'", 15))
    # an upload into the folder: its view made too, while the person stays
    a.js("navigate('/files/home/views/'), 1")
    time.sleep(1)
    a.js("window.viewsTest.made = []; 1")
    a.js(f"(() => {{ const f = new File([new Uint8Array({json.dumps(list(files['v1.odt']))})], 'up.odt'); uploadFiles([f], 'home', '/views'); return 1; }})()") if a.js("typeof uploadFiles === 'function'") else http(a, "PUT", "/api/raw/home/views/up.odt", files["v1.odt"])
    a.js("S.page.onUploaded && S.page.onUploaded('home', '/views/up.odt'), 1")
    made = a.wait("window.viewsTest.made.length >= 1 ? window.viewsTest.made : null", 120)
    ok("an upload's view made too", bool(made) and made[0].get("path") == "/views/up.odt" and made[0].get("status") == 200, json.dumps(made))
    a.js("navigate('/files/home/'), 1")
    errs = [e for e in a.errors if "favicon" not in e and "401" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
    ok("no page errors", not errs)
    if errs:
        print("ERRORS", json.dumps(errs[:10]), flush=True)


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


CHG = r"""(() => {
  globalThis.__chg = [];
  const L = zetajs.unoObject([css.util.XChangesListener], {
    changesOccurred(e) {
      const out = [];
      for (const c of e.Changes) {
        let addr = null;
        try { const el = plain(c.Element); const a = el.getRangeAddress(); addr = [a.Sheet, a.StartColumn, a.StartRow, a.EndColumn, a.EndRow]; } catch (x) {
          try { const el = plain(c.Element); addr = el.getRangeAddresses().map(a => [a.Sheet, a.StartColumn, a.StartRow, a.EndColumn, a.EndRow]); } catch (y) { addr = 'no address: ' + String(x).slice(0, 80); }
        }
        out.push([plain(c.Accessor), addr]);
      }
      globalThis.__chg.push(out);
    },
    disposing() {},
  });
  doc.addChangesListener(L);
  globalThis.__chgL = L;
  return 1;
})()"""


def s_probecells():
    """which cells changed, as Calc tells a changes listener (VBA's Worksheet_Change)"""
    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    print("ADD", ev(a, CHG), flush=True)
    ops = [
        ("enter string B2", "(() => { uno('.uno:GoToCell', [['ToPoint', 'B2']]); uno('.uno:EnterString', [['StringName', 'hello']]); return 1; })()"),
        ("api setString C3", "(() => { const s = plain(doc.getSheets().getByIndex(0)); s.getCellByPosition(2, 2).setString('api'); return 1; })()"),
        ("api setFormula D4", "(() => { const s = plain(doc.getSheets().getByIndex(0)); s.getCellByPosition(3, 3).setFormula('=1+2'); return 1; })()"),
        ("clear A1:B2", "(() => { const s = plain(doc.getSheets().getByIndex(0)); doc.getCurrentController().select(s.getCellRangeByName('A1:B2')); uno('.uno:ClearContents'); return 1; })()"),
        ("delete key B1", "(() => { const s = plain(doc.getSheets().getByIndex(0)); doc.getCurrentController().select(s.getCellRangeByName('B1')); uno('.uno:Delete'); return 1; })()"),
        ("insert row", "(() => { const s = plain(doc.getSheets().getByIndex(0)); doc.getCurrentController().select(s.getCellRangeByName('A2')); uno('.uno:InsertRowsBefore'); return 1; })()"),
        ("undo", "(() => { uno('.uno:Undo'); return 1; })()"),
        ("paste", "(() => { const s = plain(doc.getSheets().getByIndex(0)); doc.getCurrentController().select(s.getCellRangeByName('A1:B1')); uno('.uno:Copy'); doc.getCurrentController().select(s.getCellRangeByName('E5')); uno('.uno:Paste'); return 1; })()"),
        ("fill down", "(() => { const s = plain(doc.getSheets().getByIndex(0)); doc.getCurrentController().select(s.getCellRangeByName('E5:E8')); uno('.uno:FillDown'); return 1; })()"),
        ("sort", "(() => { const s = plain(doc.getSheets().getByIndex(0)); doc.getCurrentController().select(s.getCellRangeByName('A1:C3')); uno('.uno:SortAscending'); return 1; })()"),
    ]
    for label, code in ops:
        try:
            ev(a, "(globalThis.__chg = [], 1)")
            r = ev(a, code)
            time.sleep(0.4)
            print("CHG", label, r, json.dumps(ev(a, "globalThis.__chg")), flush=True)
        except Exception as e:
            print("CHG", label, "ERROR", str(e)[:200], flush=True)
    t0 = time.time()
    n = ev(a, "(() => { const s = plain(doc.getSheets().getByIndex(0)); const r = s.getCellRangeByName('A1:L3000'); const t = Date.now(); const f = r.getFormulaArray(); return [Date.now() - t, f.length]; })()")
    print("FORMULAARRAY A1:L3000", n, flush=True)
    settle(a)


def s_probe():
    """LibreOffice's bars hidden; its commands' state"""
    a.cmd("Emulation.setDeviceMetricsOverride", True, width=1400, height=900, deviceScaleFactor=1, mobile=False)
    step("A opens t.odt:", open_office(a, "t.odt"), "s")
    print("GEOM before", json.dumps(ev(a, GEOM), indent=1), flush=True)
    print("LISTEN", json.dumps(listen(a, TEXT_CMDS), indent=1), flush=True)
    time.sleep(1)
    print("STATES at first", states(a), flush=True)
    ev(a, "uno('.uno:Bold'), 1")
    time.sleep(0.5)
    print("STATES after bold", states(a), flush=True)
    ev(a, "doc.getText().getStart().setString('Hello '), 1")
    time.sleep(0.5)
    print("STATES after typing", states(a), flush=True)
    t0 = time.time()
    r = ev(a, "(() => { const lm = plain(frame.getPropertyValue('LayoutManager')); lm.setVisible(false); return lm.isVisible(); })()")
    step("setVisible(false):", r, round(time.time() - t0, 2), "s")
    time.sleep(1)
    print("GEOM hidden", json.dumps(ev(a, GEOM), indent=1), flush=True)
    a.screenshot("/var/tmp/r33-text-hidden.png")
    print("STATES after hiding", states(a)[:2000], flush=True)
    ev(a, "uno('.uno:Bold'), 1")
    time.sleep(0.5)
    print("STATES bold again (bars hidden)", states(a), flush=True)

    step("A opens small.ods:", open_office(a, "small.ods"), "s")
    print("GEOM sheet before", json.dumps(ev(a, GEOM), indent=1), flush=True)
    print("LISTEN", json.dumps(listen(a, SHEET_CMDS), indent=1), flush=True)
    time.sleep(1)
    print("STATES sheet at first", states(a), flush=True)
    ev(a, "(() => { const s = plain(doc.getCurrentController().getActiveSheet()); doc.getCurrentController().select(s.getCellRangeByName('B2')); return 1; })()")
    time.sleep(0.5)
    print("STATES sheet B2", states(a), flush=True)
    r = ev(a, "(() => { const lm = plain(frame.getPropertyValue('LayoutManager')); lm.setVisible(false); return lm.isVisible(); })()")
    time.sleep(1)
    print("GEOM sheet hidden", json.dumps(ev(a, GEOM), indent=1), flush=True)
    r = ev(a, "(() => { const lm = plain(frame.getPropertyValue('LayoutManager')); lm.setVisible(true); for (const e of lm.getElements()) { const u = plain(e).ResourceURL; if (!u.includes('menubar') && !u.includes('statusbar')) lm.hideElement(u); } return 1; })()")
    time.sleep(1)
    print("GEOM sheet: toolbars hidden, menubar and statusbar kept", json.dumps(ev(a, GEOM), indent=1), flush=True)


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
        "small.ods": ods([["a", "b", "c"], ["d", "e", "f"]]),
        "look.ods": ods([["name", "count", "a long text that overflows into the next cells"], ["apples", "12", ""], ["pears", "7", "x"]]),
        "t.odt": odt([f"paragraph {i}: the quick brown fox jumps over the lazy dog" for i in range(60)]),
    }
    for nm, data in files.items():
        print(f"uploaded {nm}: {len(data)} bytes, {http(a, 'PUT', f'/api/raw/home/{nm}', data)[0]}", flush=True)
    ONLY = [x for x in os.environ.get("ONLY", "").split(",") if x]
    if not ONLY or any(not x.startswith('probe') for x in ONLY):
        step("A opens small.ods to make files:", open_office(a, "small.ods"), "s")
        assert ev(a, r"""(() => { const p = desktop.loadComponentFromURL('private:factory/simpress', '_blank', 0, [pv('Hidden', true)]);
          p.storeToURL('file:///tmp/office/p.odp', [pv('FilterName', 'impress8')]); p.close(true); return 1; })()""") == 1
        assert put_fs(a, "/tmp/office/p.odp", "p.odp") == 200
    for n in ['bar', 'quick', 'behind', 'views', 'onetab', 'cells', 'probelook', 'probecells', 'probedip', 'probe', 'probe2', 'probe3', 'probe4', 'probe5']:
        if (not ONLY and not n.startswith('probe')) or n in ONLY:
            globals()['s_' + n]()
    errs = [e for e in a.errors if "favicon" not in e and "QRect" not in e and "mprotect" not in e and "QtSvpSalFrame" not in e]
    print("errors:", json.dumps(errs[:15]))
finally:
    a.close()
sys.exit(ok.done())
