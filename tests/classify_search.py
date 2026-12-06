"""Round 47 on a throwaway node: classification (for internal use < restricted < confidential, a
folder's for what is in it; who raises and lowers it; links, everyone and shares checked when made
and when used), shared with everyone, the files log's class column and classified opens logged at
any level, the search (names, office files' text without accents, regular expressions; whose
files each person reaches), and the pages (search, the list's tags, classify, the share window).

    python3 -I tests/classify_search.py target/release/osada"""
import http.cookiejar, io, json, os, shutil, subprocess, sys, tempfile, time, urllib.parse, urllib.request, zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

BIN = sys.argv[1]
P = 18936
S = f'http://127.0.0.1:{P}'
cdp.BASE = S
USER, PW = 'x-admin', 'cs-admin-pass-12345'
fails = 0


def ok(cond, what):
    global fails
    print(('ok   ' if cond else 'FAIL ') + what, flush=True)
    if not cond:
        fails += 1


def client():
    op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def call(method, path, body=None, raw=False):
        data = body if isinstance(body, bytes) else (None if body is None else json.dumps(body).encode())
        r = urllib.request.Request(S + path, method=method, data=data, headers={'x-shelf': '1', 'content-type': 'application/octet-stream' if isinstance(body, bytes) else 'application/json'})
        try:
            with op.open(r, timeout=30) as f:
                b = f.read()
                return f.status, (b if raw else (json.loads(b) if b.strip() else None))
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode(errors='replace')
        except OSError as e:
            return 0, str(e)
    return call


def office(parts):
    b = io.BytesIO()
    with zipfile.ZipFile(b, 'w', zipfile.ZIP_DEFLATED) as z:
        for n, t in parts.items():
            z.writestr(n, t)
    return b.getvalue()


DOCX = office({'[Content_Types].xml': '<Types/>', 'word/document.xml': '<w:document><w:body><w:p><w:r><w:t>Quarterly budget</w:t></w:r><w:r><w:t xml:space="preserve"> review: Příliš žluťoučký kůň</w:t></w:r></w:p></w:body></w:document>'})
XLSM = office({'xl/workbook.xml': '<workbook><sheets><sheet name="Plan" sheetId="1"/></sheets></workbook>',
               'xl/sharedStrings.xml': '<sst><si><t>Rozpočet 2026</t></si></sst>',
               'xl/worksheets/sheet1.xml': '<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>98765</v></c></row></sheetData></worksheet>',
               'xl/vbaProject.bin': 'binary'})
ODT = office({'mimetype': 'application/vnd.oasis.opendocument.text', 'content.xml': '<office:document-content><office:body><office:text><text:p>Dear neighbour, the fence</text:p></office:text></office:body></office:document-content>'})


def pdf(text):
    """A one-page PDF with the text in Helvetica (Round 49: osada reads it itself)."""
    stream = b'BT /F1 12 Tf 72 720 Td (' + text.encode() + b') Tj ET'
    objs = [b'<< /Type /Catalog /Pages 2 0 R >>', b'<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
            b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
            b'<< /Length %d >>\nstream\n' % len(stream) + stream + b'\nendstream',
            b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>']
    out, offs = bytearray(b'%PDF-1.4\n'), []
    for i, o in enumerate(objs, 1):
        offs.append(len(out))
        out += b'%d 0 obj\n' % i + o + b'\nendobj\n'
    x = len(out)
    out += b'xref\n0 %d\n0000000000 65535 f \n' % (len(objs) + 1) + b''.join(b'%010d 00000 n \n' % o for o in offs)
    out += b'trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n' % (len(objs) + 1, x)
    return bytes(out)


def q(params):
    return '/api/search?' + urllib.parse.urlencode(params)


def until(f, secs=40):
    end = time.time() + secs
    v = None
    while time.time() < end:
        v = f()
        if v:
            return v
        time.sleep(0.5)
    return v


T = tempfile.mkdtemp(prefix='clsearch-', dir='/var/tmp')
os.makedirs(T + '/data')
env = {'PATH': '/usr/bin:/bin', 'OSADA_DATA': T + '/data'}
subprocess.run([BIN, 'user', 'add', USER, '--admin'], input=PW + '\n', text=True, env=env, check=True, capture_output=True)
node = subprocess.Popen([BIN, 'serve'], env={**env, 'OSADA_BIND': f'127.0.0.1:{P}', 'OSADA_LINK_BIND': f'127.0.0.1:{P + 1}', 'OSADA_COOKIE': 'osada_cs', 'OSADA_NODE': 'xc',
                                             'OSADA_LOGS_ROUND': '1', 'OSADA_SEARCH_WALK': '3'},
                        stdout=open(T + '/serve.log', 'w'), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
b = None
try:
    a = client()
    for _ in range(100):
        if a('POST', '/api/signin', {'name': USER, 'password': PW})[0] == 200:
            break
        time.sleep(0.2)
    a('GET', '/api/me')
    people = {}
    for name in ('bob', 'carol'):
        s, v = a('POST', '/api/admin/users', {'name': name, 'display': name.title(), 'ou': 1, 'password': f'{name}-pass-123456'})
        c = client()
        c('POST', '/api/signin', {'name': name, 'password': f'{name}-pass-123456'})
        c('GET', '/api/me')
        people[name] = c
    bob, carol, anon = people['bob'], people['carol'], client()
    for d in ('docs', 'pub', 'team'):
        a('POST', '/api/mkdir', {'loc': 'home', 'path': d})
    files = {'docs/report.docx': DOCX, 'docs/plan.xlsm': XLSM, 'letter.odt': ODT, 'manual.pdf': pdf('the quarterly zeppelin manual'), 'notes.txt': b'hello invoice   4711 from the notes',
             'pub/open.txt': b'open to all', 'pub/secret.txt': b'the secret recipe', 'pub/later.txt': b'later', 'team/x.txt': b'team text'}
    for p, body in files.items():
        s, _ = a('PUT', '/api/raw/home/' + p, body)
        assert s == 200, (p, s)

    # ---- classification
    s, v = a('POST', '/api/class', {'loc': 'home', 'path': 'docs', 'class': 'restricted'})
    ok(s == 200 and v['class'] == 'restricted' and v['own'] == 'restricted', f'the docs folder is restricted ({s} {v})')
    s, v = a('GET', '/api/class?loc=home&path=docs/report.docx')
    ok(s == 200 and v['class'] == 'restricted' and v['own'] == '' and v['from'] == '/docs', f'what is in it is restricted by it ({v})')
    s, v = a('GET', '/api/ls/home/docs')
    ok(s == 200 and v.get('class') == 'restricted' and all(e.get('class') == 'restricted' for e in v['entries']), 'the list says so, for the folder and each file')
    s, v = a('POST', '/api/links', {'loc': 'home', 'path': 'docs/report.docx'})
    ok(s == 400 and 'no public links' in str(v), f'no public link for it ({s} {v})')
    s, v = a('POST', '/api/everyone', {'loc': 'home', 'path': 'docs'})
    ok(s == 400 and 'named people only' in str(v), f'not shared with everyone ({s} {v})')
    s, v = a('POST', '/api/class', {'loc': 'home', 'path': 'pub/secret.txt', 'class': 'confidential'})
    ok(s == 200 and v['class'] == 'confidential', 'pub/secret.txt confidential')
    s, link = a('POST', '/api/links', {'loc': 'home', 'path': 'pub'})
    ok(s == 200, f'a public link to pub (made before later.txt is classified) ({s})')
    s, e = a('POST', '/api/everyone', {'loc': 'home', 'path': 'pub', 'write': False})
    ok(s == 200 and e['loc'].startswith('e'), f'pub shared with everyone ({s} {e})')
    eloc = e['loc']
    s, lst = bob('GET', '/api/everyone')
    ok(s == 200 and any(x['loc'] == eloc and x['name'] == 'pub' and x['display'] for x in lst), f'bob sees it among what is shared with everyone ({lst})')
    s, v = bob('GET', f'/api/ls/{eloc}')
    names = sorted(x['name'] for x in v.get('entries', [])) if s == 200 else v
    ok(names == ['later.txt', 'open.txt'], f'bob lists pub without the confidential file ({names})')
    s, body = bob('GET', f'/api/raw/{eloc}/open.txt', raw=True)
    ok(s == 200 and body == b'open to all', f'bob reads open.txt ({s})')
    s, _ = bob('GET', f'/api/raw/{eloc}/secret.txt', raw=True)
    ok(s == 403, f'but not secret.txt, named people only ({s})')
    s, _ = bob('PUT', f'/api/raw/{eloc}/bob.txt', b'x')
    ok(s == 403, f'read only for everyone ({s})')
    s, body = anon('GET', f"/s/{link['token']}/raw/later.txt", raw=True)
    ok(s == 200 and body == b'later', f'anyone with the link reads later.txt ({s})')
    s, _ = anon('GET', f"/s/{link['token']}/raw/secret.txt", raw=True)
    ok(s == 403, f'not secret.txt through the link ({s})')
    s, v = a('POST', '/api/class', {'loc': 'home', 'path': 'pub/later.txt', 'class': 'internal'})
    ok(s == 200 and 'links' in v.get('stops', []), f'later.txt for internal use: its folder\'s link is said to stop ({v.get("stops")})')
    s, _ = anon('GET', f"/s/{link['token']}/raw/later.txt", raw=True)
    ok(s == 403, f'the link made before no longer gives later.txt ({s})')
    s, v = anon('GET', f"/s/{link['token']}/ls")
    ok(s == 200 and sorted(x['name'] for x in v['entries']) == ['open.txt'], f'nor lists it ({v})')
    s, body = bob('GET', f'/api/raw/{eloc}/later.txt', raw=True)
    ok(s == 200, f'everyone here still opens an internal file ({s})')
    s, sh = a('POST', '/api/shares', {'loc': 'home', 'path': 'team', 'user': 'bob', 'write': True})
    sloc = f"s{sh['id']}"
    s, v = bob('POST', '/api/class', {'loc': sloc, 'path': 'x.txt', 'class': 'confidential'})
    ok(s == 200 and v['class'] == 'confidential' and v['may_lower'] is False, f'bob, who may change team/x.txt, raises it ({s} {v})')
    s, v = bob('POST', '/api/class', {'loc': sloc, 'path': 'x.txt', 'class': 'internal'})
    ok(s == 403, f'but does not lower it ({s} {v})')
    s, v = a('POST', '/api/class', {'loc': 'home', 'path': 'team/x.txt', 'class': 'restricted'})
    ok(s == 200 and v['class'] == 'restricted', f'its owner lowers it ({s} {v})')
    s, sh2 = a('POST', '/api/shares', {'loc': 'home', 'path': 'pub/secret.txt', 'user': 'carol'})
    ok(s == 200, 'secret.txt shared with carol by name')
    s, it = a('GET', '/api/shares/item?loc=home&path=pub/secret.txt')
    ok(s == 200 and it['class']['class'] == 'confidential' and not it['class']['links'] and not it['class']['everyone'] and not it['class']['federated'], f'the share window hears what it keeps closed ({it.get("class") if s == 200 else it})')
    s, it = a('GET', '/api/shares/item?loc=home&path=pub')
    ok(s == 200 and it['everyone'] and it['everyone']['loc'] == eloc and it['class']['within'] == 'confidential', f'and that pub is shared with everyone, holding a confidential file ({it.get("everyone")})')

    # ---- logs: minimal, but classified opens logged
    s, ov = a('GET', '/api/admin/overview')
    st = ov['settings']
    ok(st.get('classified') == {'restricted': True, 'confidential': True}, f'classified opens logged by default ({st.get("classified")})')
    st['logs']['access']['verbosity'] = 'minimal'
    s, v = a('POST', '/api/admin/settings', st)
    ok(s == 200, f'the files log at minimal ({s} {v})')
    time.sleep(3)
    cloc = f"s{sh2['id']}"
    s, body = carol('GET', f'/api/raw/{cloc}', raw=True)
    ok(s == 200 and body == b'the secret recipe', f'carol, named, reads the confidential file ({s})')
    bob('GET', f'/api/raw/{eloc}/open.txt', raw=True)

    def ql(qs):
        now = int(time.time() * 1000)
        s, r = a('POST', '/api/admin/logs/ql', {'q': qs, 'from': now - 600_000, 'to': now + 5000})
        return r['rows'] if s == 200 else []
    rows = until(lambda: ql('dataset = files | filter class = "confidential" | fields user, op, class, how, client, path'), 20)
    ok(any(r[0] == 'carol' and r[1] == 'read' and r[2] == 'confidential' and r[4] for r in rows or []), f'carol\'s open is in the files log with its class and address ({rows})')
    rows = ql('dataset = files | filter op = "read" | fields user, path, class')
    ok(not any(r[1] == '/pub/open.txt' for r in rows), f'an unclassified read is not, at minimal ({rows})')
    st['classified'] = {'restricted': True, 'confidential': False}
    a('POST', '/api/admin/settings', st)
    time.sleep(3)
    n0 = len(ql('dataset = files | filter class = "confidential" and user = "carol"'))
    carol('GET', f'/api/raw/{cloc}', raw=True)
    time.sleep(4)
    n1 = len(ql('dataset = files | filter class = "confidential" and user = "carol"'))
    ok(n1 == n0, f'with confidential opens no longer logged, nothing more ({n0} → {n1})')
    st['classified'] = {'restricted': True, 'confidential': True}
    a('POST', '/api/admin/settings', st)

    # ---- the search
    def hits(c, **p):
        s, r = c('GET', q(p))
        return r['hits'] if s == 200 else []
    h = until(lambda: hits(a, q='budget', how='text'))
    ok(h and h[0]['path'] == '/docs/report.docx' and h[0]['class'] == 'restricted' and '' in (h[0]['snippet'] or ''), f'the docx is found by a word in it, the word marked ({h})')
    h = hits(a, q='zlutoucky KUN', how='text')
    ok([x['name'] for x in h] == ['report.docx'], f'without the accents and the case ({h})')
    h = hits(a, q='rozpocet', how='text')
    ok([x['name'] for x in h] == ['plan.xlsm'], f'a macro workbook by its cells ({h})')
    h = hits(a, q='98765', how='text')
    ok([x['name'] for x in h] == ['plan.xlsm'], f'and its numbers ({h})')
    h = hits(a, q='neighbour', how='text')
    ok([x['name'] for x in h] == ['letter.odt'], f'an OpenDocument text ({h})')
    h = hits(a, q='zeppelin', how='text')
    ok([x['name'] for x in h] == ['manual.pdf'] and 'zeppelin' in (h[0]['snippet'] or ''), f'a PDF by a word in it, read by osada itself ({h})')
    h = hits(a, q='invoice\\s+\\d{4}', how='regex')
    ok([x['name'] for x in h] == ['notes.txt'] and 'invoice 4711' in h[0]['snippet'], f'a regular expression over the contents ({h})')
    h = hits(a, q='INVOICE', how='regex', case='1')
    ok(h == [], 'with match case, not in another case')
    s, r = a('GET', q({'q': '(unclosed', 'how': 'regex'}))
    ok(s == 400 and 'regular expression' in str(r), f'a broken expression is said so ({s})')
    h = hits(a, q='plan', kind='spreadsheet')
    ok([x['name'] for x in h] == ['plan.xlsm'], f'by name and kind ({h})')
    h = hits(a, q='', class_='x') if False else hits(a, q='t', **{'class': 'confidential'})
    ok([x['name'] for x in h] == ['secret.txt'], f'by classification ({h})')
    h = hits(bob, q='open', how='text')
    ok(any(x['name'] == 'open.txt' and x['loc'] == eloc and x['scope'] == 'everyone' for x in h), f'bob finds what is shared with everyone ({h})')
    h = hits(bob, q='secret recipe', how='text') + hits(bob, q='budget', how='text') + hits(bob, q='later', how='text', scope='everyone')
    ok([x['name'] for x in h] == ['later.txt'], f'but not the confidential one, nor another\'s own files ({h})')
    h = hits(bob, q='team', how='text')
    ok(any(x['name'] == 'x.txt' and x['loc'] == sloc and x['scope'] == 'shared' and x['class'] == 'restricted' for x in h), f'and what is shared with him by name ({h})')
    h = hits(carol, q='recipe', how='text')
    ok(any(x['name'] == 'secret.txt' and x['loc'] == cloc for x in h), f'carol finds the confidential file shared with her ({h})')
    s, e2 = a('POST', '/api/everyone', {'loc': 'home', 'path': 'notes.txt'})
    h = until(lambda: hits(bob, q='invoice', how='text'), 15)
    ok(h and h[0]['loc'] == e2['loc'] and h[0]['path'] == '/', f'a file shared with everyone is found at once ({h})')
    s, _ = a('POST', '/api/mv', {'loc': 'home', 'moves': [{'from': '/docs', 'to': '/docs2'}]})
    s, v = a('GET', '/api/class?loc=home&path=docs2/report.docx')
    ok(v['class'] == 'restricted', f'a moved folder keeps its classification ({v})')
    h = until(lambda: [x for x in hits(a, q='budget', how='text') if x['path'] == '/docs2/report.docx'], 15)
    ok(bool(h), 'and the search finds it where it went')
    a('POST', '/api/rm', {'loc': 'home', 'paths': ['/notes.txt']})
    s, lst = bob('GET', '/api/everyone')
    ok(not any(x['name'] == 'notes.txt' for x in lst), 'a deleted file is no longer shared with everyone')
    ok(until(lambda: hits(bob, q='invoice', how='text') == [], 15), 'nor found')
    a('PUT', '/api/raw/home/fresh.md', b'# zebra crossing')
    h = until(lambda: hits(a, q='zebra', how='text'), 15)
    ok(h and h[0]['name'] == 'fresh.md', f'a new file is found within seconds ({h})')

    # ---- the pages
    b = cdp.Browser()
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')")
    b.focus('#si-name'); b.type(USER); b.focus('#si-pw'); b.type(PW); b.key('Enter')
    ok(b.wait("!!document.querySelector('#who a.navlink')", 15), 'the admin signs in in a browser')
    b.load('/search?q=budget&how=text')
    ok(b.wait("document.querySelectorAll('.search-hits tbody tr').length === 1 && !!document.querySelector('.search-hits mark')", 15), 'the search page shows the hit, the word marked')
    ok('restricted' in b.text('.search-hits'), 'with its classification')
    # the marked words stay readable: WCAG contrast of the mark's text over what is under it, night and day
    contrast = """(() => { const rgb = c => (c.match(/[\\d.]+/g) || []).map(Number);
      const lum = ([r, g, b]) => { const f = v => { v /= 255; return v <= .03928 ? v / 12.92 : Math.pow((v + .055) / 1.055, 2.4); }; return .2126 * f(r) + .7152 * f(g) + .0722 * f(b); };
      const m = document.querySelector('.snip mark') || document.querySelector('.search-hits mark');
      let layers = [], el = m;
      while (el) { const c = rgb(getComputedStyle(el).backgroundColor); if (c.length === 4 ? c[3] > 0 : c.length === 3) layers.push(c); if (c.length === 3 || (c.length === 4 && c[3] === 1)) break; el = el.parentElement; }
      let bg = [255, 255, 255]; for (const c of layers.reverse()) { const a = c.length === 4 ? c[3] : 1; bg = bg.map((v, i) => c[i] * a + v * (1 - a)); }
      const fg = rgb(getComputedStyle(m).color), a = lum(fg), z = lum(bg);
      return Math.round((Math.max(a, z) + .05) / (Math.min(a, z) + .05) * 10) / 10; })()"""
    for theme in ('night', 'day'):
        b.js(f"document.documentElement.classList.remove('theme-night', 'theme-day'); document.documentElement.classList.add('theme-{theme}')")
        cr = b.js(contrast)
        ok(cr and cr >= 4.5, f'the marked words read well at {theme} (contrast {cr}:1)')
    b.load('/search')
    ok(b.wait("document.body.textContent.includes('shared with everyone on this instance') && document.body.textContent.includes('pub/')", 15), 'with nothing asked, what is shared with everyone')
    b.load('/files/home/')
    b.wait("!!document.querySelector('table.files tbody tr')", 15)
    ok(b.js("[...document.querySelectorAll('table.files tbody tr')].some(tr => tr.textContent.includes('docs2/') && tr.querySelector('.tag.cls-restricted'))"), 'the list tags the restricted folder')
    b.js("[...document.querySelectorAll('table.files tbody tr')].find(tr => tr.textContent.includes('fresh.md')).click()")
    b.js("[...document.querySelectorAll('.toolbar button')].find(x => x.textContent === 'classify').click()")
    ok(b.wait("!!document.querySelector('select.cls-pick')", 10), 'classify opens its window')
    b.js("const s = document.querySelector('select.cls-pick'); s.value = 'internal'; s.dispatchEvent(new Event('change'))")
    b.js("[...document.querySelectorAll('.dlg-buttons button')].find(x => x.textContent === 'save').click()")
    ok(b.wait("[...document.querySelectorAll('table.files tbody tr')].some(tr => tr.textContent.includes('fresh.md') && tr.querySelector('.tag.cls-internal'))", 10), 'fresh.md is for internal use, in the list at once')
    s, v = a('GET', '/api/class?loc=home&path=fresh.md')
    ok(v['class'] == 'internal', f'and on the server ({v})')
    b.js("[...document.querySelectorAll('table.files tbody tr')].find(tr => tr.textContent.includes('pub/')).click()")
    b.js("[...document.querySelectorAll('.toolbar button')].find(x => x.textContent === 'share').click()")
    ok(b.wait("document.body.textContent.includes('everyone on this instance (never other instances)') && document.body.textContent.includes('shared with everyone here')", 10), 'the share window says pub is shared with everyone')
    b.key('Escape')
    b.js("[...document.querySelectorAll('table.files tbody tr')].find(tr => tr.textContent.includes('docs2/')).click()")
    b.js("[...document.querySelectorAll('.toolbar button')].find(x => x.textContent === 'share').click()")
    ok(b.wait("document.body.textContent.includes('restricted: no public links') && document.body.textContent.includes('restricted: named people only, not everyone')", 10), 'and for the restricted folder, that it has no links and is not for everyone')
    errs = [e for e in b.errors if e.startswith('exception')]
    ok(not errs, f'no script errors on the pages ({errs[:3]})')
finally:
    if b:
        b.close()
    node.terminate()
    node.wait()
    if fails:
        print(f'{fails} failed; the node\'s log: {T}/serve.log')
    else:
        shutil.rmtree(T, ignore_errors=True)
print('all ok' if not fails else f'{fails} FAILED')
sys.exit(1 if fails else 0)
