"""What the office's tests share: a real osada of their own with three people, browsers and
programs that open files in it, files to open, and LibreOffice to look at what was saved.
Run by run.sh, in its container (Containerfile)."""
import http.cookiejar
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import cdp  # noqa: E402

BIN = os.environ.get('OSADA_BIN', '/c/out/osada')
CRAFT = os.environ.get('OSADA_CRAFT', '/c/out/site/craft')
OUT = os.environ.get('OSADA_TEST_OUT', '/tmp/office-test')
GL = ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--enable-features=SharedArrayBuffer', '--disable-dev-shm-usage']
PEOPLE = ('anna', 'bob', 'cyril')
quote = lambda p: urllib.parse.quote(p.strip('/'))
pw = lambda name: f'{name}-pass-123456'


class Http:
    """One person's requests, as a program makes them."""

    def __init__(self, base):
        self.base, self.jar = base, http.cookiejar.CookieJar()
        self.op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))

    def __call__(self, method, path, body=None, raw=False, headers=None):
        data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
        h = {'x-shelf': '1', 'content-type': 'application/octet-stream' if isinstance(body, bytes) else 'application/json', **(headers or {})}
        try:
            with self.op.open(urllib.request.Request(self.base + path, method=method, data=data, headers=h), timeout=30) as f:
                b = f.read()
                self.head = f.headers
                return f.status, b if raw else json.loads(b) if b.strip() else None
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode(errors='replace')
        except OSError as e:
            return 0, str(e)

    def signin(self, name):
        s, v = self('POST', '/api/signin', {'name': name, 'password': pw(name)})
        assert s == 200, (name, s, v)
        self('GET', '/api/me')
        return self

    def get(self, loc, path):
        s, b = self('GET', f'/api/raw/{loc}/{quote(path)}', raw=True)
        assert s == 200, (path, s)
        return b

    def put(self, loc, path, b, headers=None):
        s, v = self('PUT', f'/api/raw/{loc}/{quote(path)}?mkdirs=1', b, headers=headers)
        assert s in (200, 201), (path, s, v)
        return v

    def file(self, loc, path):
        s, v = self('GET', f'/api/ls/{loc}/{quote(path)}')
        assert s == 200, (path, s, v)
        return v['file']


class Osada:
    """osada with node and people of its own, in a folder that goes with it."""

    def __init__(self, port=18970, env=None):
        self.port, self.base = port, f'http://127.0.0.1:{port}'
        self.dir = tempfile.mkdtemp(prefix='osada-office-', dir='/var/tmp')
        os.makedirs(self.dir + '/data')
        self.env = {'PATH': '/usr/bin:/bin', 'OSADA_DATA': self.dir + '/data', 'OSADA_CRAFT': CRAFT, 'OSADA_BIND': f'127.0.0.1:{port}', 'OSADA_LINK_BIND': f'127.0.0.1:{port + 1}',
                    'OSADA_COOKIE': 'osada_o', 'OSADA_NODE': 'office', **(env or {})}
        subprocess.run([BIN, 'user', 'add', 'anna', '--admin'], input=pw('anna') + '\n', text=True, env=self.env, check=True, capture_output=True)
        self.proc = None
        self.start()
        self.anna = Http(self.base).signin('anna')
        for n in PEOPLE[1:]:
            s, v = self.anna('POST', '/api/admin/users', {'name': n, 'display': n.title(), 'ou': 1, 'password': pw(n)})
            assert s == 200, v
        self.bob, self.cyril = (Http(self.base).signin(n) for n in PEOPLE[1:])
        cdp.BASE = self.base

    def start(self):
        self.proc = subprocess.Popen([BIN, 'serve'], env=self.env, stdout=open(self.dir + '/serve.log', 'a'), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        for _ in range(300):
            if Http(self.base)('GET', '/api/me')[0]:
                return
            time.sleep(0.1)
        raise RuntimeError('osada did not start: ' + open(self.dir + '/serve.log').read()[-3000:])

    def stop(self, how='term'):
        """How a restart, or a dead machine, looks to whoever is connected."""
        (self.proc.kill if how == 'kill' else self.proc.terminate)()
        self.proc.wait()

    def share(self, path, *names, write=True):
        """Anna's file shared; what it is called for them ({name: loc})."""
        locs = {}
        for n in names:
            s, v = self.anna('POST', '/api/shares', {'loc': 'home', 'path': path, 'user': n, 'write': write})
            assert s == 200, v
            s, v = getattr(self, n)('GET', '/api/shares')
            locs[n] = next(x['loc'] for x in v['with_me'] if x['name'] == path.rsplit('/', 1)[-1])
        return locs

    def close(self, keep=False):
        self.stop()
        if keep:
            shutil.copy(self.dir + '/serve.log', OUT + '/serve.log')
        shutil.rmtree(self.dir, ignore_errors=True)


class Tab(cdp.Browser):
    """A browser of one person's, with one page."""

    def __init__(self, osada, who, args=()):
        super().__init__([*GL, *args])
        self.osada, self.who = osada, who
        self.load('/signin')
        s = self.js(f"fetch('/api/signin', {{method: 'POST', headers: {{'content-type': 'application/json', 'x-shelf': '1'}}, body: JSON.stringify({{name: {json.dumps(who)}, password: {json.dumps(pw(who))}}})}}).then(r => r.status)")
        assert s == 200, s

    def open(self, loc, path, ro=False, wait=True):
        self.load('/craft/open?' + urllib.parse.urlencode({'loc': loc, 'path': path, **({'ro': '1'} if ro else {})}))
        if wait and not self.up():
            raise RuntimeError(f'{self.who}: {path} did not open: {self.js("document.body.innerText")!r} {self.errors[-5:]}')
        return self

    def up(self, secs=90):
        return self.wait("window.osadaCraft && ['live', 'offline', 'looking'].includes(osadaCraft.said.phase) && document.querySelector('#opening').hidden", secs)

    def wait(self, what, secs=20):
        # an element is worth nothing outside its page
        return super().wait(f'(v => v instanceof Node ? true : v)({what})', secs)

    def said(self):
        return self.js('osadaCraft.said')

    def run(self, id, /, **params):
        """One of the editor's commands, as its buttons run them."""
        r = self.js(f'osadaCraft.cmd({json.dumps(id)}, {json.dumps(params)}).then(r => ({{r}}), e => ({{e: String(e && e.message || e)}}))')
        if 'e' in r:
            raise RuntimeError(f'{id}: {r["e"]}')
        return r['r']

    def quiet(self, secs=30):
        """Until everything it did is in the file."""
        return self.wait("!osadaCraft.said.unsaved && !osadaCraft.said.saving && osadaCraft.said.phase === 'live'", secs)

    def shot(self, name):
        os.makedirs(OUT, exist_ok=True)
        self.screenshot(f'{OUT}/{name}.png')


# ---- files ----------------------------------------------------------------------------------------

W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'


def esc(t):
    return t.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;')


def packed(files):
    b = io.BytesIO()
    with zipfile.ZipFile(b, 'w', zipfile.ZIP_DEFLATED) as z:
        for n, c in files.items():
            z.writestr(n, c)
    return b.getvalue()


def swap(b, was, now):
    """The file with other words in it, as another program would write it."""
    z = zipfile.ZipFile(io.BytesIO(b))
    out = packed({n: z.read(n).replace(f'>{was}<'.encode(), f'>{now}<'.encode()) for n in z.namelist()})
    assert out and any(f'>{now}<'.encode() in z2 for z2 in (zipfile.ZipFile(io.BytesIO(out)).read(n) for n in z.namelist())), was
    return out


def docx(*paras):
    ct = (HEAD + '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
          '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
    rel = (HEAD + '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" '
           'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
    body = ''.join(f'<w:p><w:r><w:t xml:space="preserve">{esc(p)}</w:t></w:r></w:p>' for p in paras)
    return packed({'[Content_Types].xml': ct, '_rels/.rels': rel, 'word/document.xml': HEAD + f'<w:document {W}><w:body>{body}</w:body></w:document>'})


def docx_text(b):
    """The paragraphs' text, as the file has it."""
    x = zipfile.ZipFile(io.BytesIO(b)).read('word/document.xml').decode()
    un = lambda t: t.replace('&lt;', '<').replace('&gt;', '>').replace('&quot;', '"').replace('&apos;', "'").replace('&amp;', '&')
    return [un(''.join(re.findall(r'<w:t(?: [^>]*)?>([^<]*)</w:t>', p))) for p in re.findall(r'<w:p[ >].*?</w:p>', x, re.S)]


def xlsx(rows):
    """One sheet; numbers and words, a string that begins with = is a formula."""
    from xml.sax.saxutils import escape
    def cell(r, c, v):
        ref = f'{chr(65 + c)}{r + 1}'
        if isinstance(v, (int, float)):
            return f'<c r="{ref}"><v>{v}</v></c>'
        if v.startswith('='):
            return f'<c r="{ref}"><f>{escape(v[1:])}</f></c>'
        return f'<c r="{ref}" t="inlineStr"><is><t>{escape(v)}</t></is></c>'
    n = 'http://schemas.openxmlformats.org'
    sheet = ''.join(f'<row r="{r + 1}">' + ''.join(cell(r, c, v) for c, v in enumerate(row) if v is not None) + '</row>' for r, row in enumerate(rows))
    return packed({
        '[Content_Types].xml': HEAD + f'<Types xmlns="{n}/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
        '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>',
        '_rels/.rels': HEAD + f'<Relationships xmlns="{n}/package/2006/relationships"><Relationship Id="rId1" Type="{n}/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        'xl/workbook.xml': HEAD + f'<workbook xmlns="{n}/spreadsheetml/2006/main" xmlns:r="{n}/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>',
        'xl/_rels/workbook.xml.rels': HEAD + f'<Relationships xmlns="{n}/package/2006/relationships"><Relationship Id="rId1" Type="{n}/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>',
        'xl/worksheets/sheet1.xml': HEAD + f'<worksheet xmlns="{n}/spreadsheetml/2006/main"><sheetData>{sheet}</sheetData></worksheet>'})


def lo(b, ext, to):
    """What LibreOffice makes of a file (it opens it at least)."""
    d = tempfile.mkdtemp(prefix='osada-lo-', dir='/var/tmp')
    try:
        with open(f'{d}/a.{ext}', 'wb') as f:
            f.write(b)
        subprocess.run(['soffice', f'-env:UserInstallation=file://{d}/profile', '--headless', '--convert-to', to, '--outdir', d + '/out', f'{d}/a.{ext}'],
                       check=True, capture_output=True, timeout=180, stdin=subprocess.DEVNULL, env={'PATH': '/usr/bin:/bin', 'HOME': d})
        n = f'{d}/out/a.{to.split(":")[0]}'
        return open(n, 'rb').read() if os.path.exists(n) else None
    finally:
        shutil.rmtree(d, ignore_errors=True)


def xlsx_text(b):
    """What the cells show, as LibreOffice calculates them: rows of words."""
    c = lo(b, 'xlsx', 'csv')
    return [l.split(',') for l in c.decode().splitlines()] if c is not None else None


def pptx(*slides):
    """A slide each, with a text box of these words."""
    page = ''.join(f'<draw:page draw:name="p{i}" draw:master-page-name="Default"><draw:frame svg:width="20cm" svg:height="3cm" svg:x="3cm" svg:y="3cm"><draw:text-box><text:p>{esc(t)}</text:p></draw:text-box></draw:frame></draw:page>' for i, t in enumerate(slides))
    ns = ' '.join(f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"' for k, v in {'office': 'office', 'style': 'style', 'text': 'text', 'draw': 'drawing', 'svg': 'svg-compatible', 'fo': 'xsl-fo-compatible', 'presentation': 'presentation'}.items())
    x = (HEAD + f'<office:document {ns} office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.presentation"><office:automatic-styles><style:page-layout style:name="PM0"><style:page-layout-properties fo:page-width="28cm" fo:page-height="15.75cm"/></style:page-layout></office:automatic-styles>'
         f'<office:master-styles><style:master-page style:name="Default" style:page-layout-name="PM0"/></office:master-styles><office:body><office:presentation>{page}</office:presentation></office:body></office:document>')
    return lo(x.encode(), 'fodp', 'pptx')


def pptx_text(b):
    """Each slide's words."""
    z = zipfile.ZipFile(io.BytesIO(b))
    rel = dict(re.findall(r'<Relationship [^>]*?Id="([^"]+)"[^>]*?Target="([^"]+)"', z.read('ppt/_rels/presentation.xml.rels').decode()))
    rel.update({i: t for t, i in re.findall(r'<Relationship [^>]*?Target="([^"]+)"[^>]*?Id="([^"]+)"', z.read('ppt/_rels/presentation.xml.rels').decode())})
    ids = re.findall(r'<p:sldId [^>]*?r:id="([^"]+)"', z.read('ppt/presentation.xml').decode())
    return [''.join(re.findall(r'<a:t>([^<]*)</a:t>', z.read('ppt/' + rel[i].removeprefix('/ppt/')).decode())) for i in ids]


# ---- how it went ------------------------------------------------------------------------------------

class Check:
    def __init__(self):
        self.bad = []

    def __call__(self, ok, what, more=''):
        print(('ok    ' if ok else 'FAIL  ') + what + ('' if ok else f'   {more}'), flush=True)
        if not ok:
            self.bad.append(what)
        return ok


def until(f, secs=20, every=0.2):
    """What f gives once it gives something (what is not there yet is no error)."""
    end = time.time() + secs
    while True:
        try:
            v = f()
        except OSError:
            v = None
        if v or time.time() > end:
            return v
        time.sleep(every)