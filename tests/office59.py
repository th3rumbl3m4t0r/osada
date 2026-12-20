"""Round 59: the tab's LibreOffice stays out of sight on a folder's page after a file's page (its
look is app.css's, not officeview.css's, a part that goes 15 s after the file's page). In headless
Chromium (tests/cdp.py), run by tests/office28.sh with TEST=office59."""
import base64, io, json, os, sys, time, zipfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

cdp.BASE, NAME, PW, D = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]


def docx(paras):
    """a small Word document of its own"""
    b = io.BytesIO()
    with zipfile.ZipFile(b, 'w') as z:
        z.writestr('[Content_Types].xml', '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                   '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
                   '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
        z.writestr('_rels/.rels', '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   '<Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr('word/document.xml', '<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>'
                   + ''.join(f'<w:p><w:r><w:t>{p}</w:t></w:r></w:p>' for p in paras) + '</w:body></w:document>')
    return b.getvalue()


DOC = docx(['A hundred years', 'of looking at the castle', 'and its gardens.'])
fails = 0


def ok(what, cond, more=''):
    global fails
    print(('ok   ' if cond else 'FAIL ') + what, '' if cond else more, flush=True)
    fails += 0 if cond else 1


FRAME = """JSON.stringify([...document.querySelectorAll('iframe.office-frame')].map(f => { const c = getComputedStyle(f);
  return { shown: f.classList.contains('shown'), position: c.position, opacity: c.opacity, z: c.zIndex, pe: c.pointerEvents }; }))"""

b = cdp.Browser()
try:
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')", 10)
    b.focus('#si-name'); b.type(NAME); b.focus('#si-pw'); b.type(PW); b.key('Enter')
    assert b.wait("location.pathname === '/'", 10), 'not signed in'
    ov = b.js("fetch('/api/admin/overview', {headers: {'x-shelf': '1'}}).then(r => r.json())")
    p, me = ov["placement"], ov["me"]
    coop = {"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"}
    p["modules"]["zetaoffice"] = {"kind": "web", "title": "office", "node": me, "site": {"names": [], "under_web": True, "office": True, "content": {"kind": "static"}, "headers": coop}}
    ok('the office at /web/zetaoffice/', b.js(f"fetch('/api/admin/placement', {{method: 'POST', headers: {{'content-type': 'application/json', 'x-shelf': '1'}}, body: {json.dumps(json.dumps(p))}}}).then(r => r.status)") == 200)
    b64 = base64.b64encode(DOC).decode()
    for n in ('a doc.docx', 'b doc.docx', 'c doc.docx'):
        q = n.replace(' ', '%20')
        ok(f'{n} put', b.js(f"fetch('/api/raw/home/{q}', {{method:'PUT', headers:{{'x-shelf':'1'}}, body: Uint8Array.from(atob('{b64}'), c => c.charCodeAt(0))}}).then(r => r.status)") in (200, 201))
    b.load('/files/home/')
    b.wait("typeof navigate === 'function'", 20)
    b.js("navigate('/view/home/a%20doc.docx'), 1")
    ok('a .docx: the office over the page', b.wait("!!document.querySelector('iframe.office-frame.shown')", 10))
    time.sleep(6)
    b.js("navigate('/files/home/'), 1")
    ok('back to the folder: the frame out of sight', b.wait("location.pathname === '/files/home/' && !document.querySelector('iframe.office-frame.shown')", 10))
    t0 = time.time()
    while time.time() - t0 < 25:
        time.sleep(1)
    ok('officeview.css gone meanwhile (the part dropped)', not b.js("!!document.querySelector('link[href*=\"officeview.css\"]')"))
    fr = json.loads(b.js(FRAME))
    ok('the frame still there (the folder\'s views, the next file)', len(fr) == 1, fr)
    ok('... out of sight: fixed, transparent, behind, no clicks', all(f['position'] == 'fixed' and f['opacity'] == '0' and f['z'] == '-1' and f['pe'] == 'none' for f in fr), fr)
    b.js("navigate('/view/home/b%20doc.docx'), 1")
    ok('the next .docx: the office over the page again', b.wait("!!document.querySelector('iframe.office-frame.shown')", 10))
    fr = json.loads(b.js(FRAME))
    ok('... over the whole window', any(f['shown'] and f['opacity'] == '1' and f['z'] == '400' for f in fr), fr)
    print('errors', [e for e in b.errors if 'api/account' not in e][:6])
finally:
    b.close()
print('FAILS', fails)
sys.exit(1 if fails else 0)
