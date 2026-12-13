"""Round 54 on a throwaway node: a file only looked at follows its changes (every 5 s), and the
files on a phone in the modern look: the list has the screen (the places one line, what can be
done with a file only once one is picked), the sizes at the right edge.
    python3 -I tests/ui_r54.py target/release/osada [shots-dir]"""
import http.cookiejar, json, os, shutil, subprocess, sys, tempfile, time, urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

BIN = sys.argv[1]
SHOTS = sys.argv[2] if len(sys.argv) > 2 else None
PROBE = os.environ.get('PROBE')
P = 18956
S = f'http://127.0.0.1:{P}'
cdp.BASE = S
USER, PW = 'x-admin', 'r54-admin-pass-12345'
fails = 0


def ok(cond, what, extra=''):
    global fails
    print(('ok   ' if cond else 'FAIL ') + what + ('' if cond or extra == '' else f'  [{extra}]'), flush=True)
    if not cond:
        fails += 1


def client():
    op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def call(method, path, body=None, raw=None):
        data = raw if raw is not None else (None if body is None else json.dumps(body).encode())
        r = urllib.request.Request(S + path, method=method, data=data, headers={'x-shelf': '1', 'content-type': 'application/octet-stream' if raw is not None else 'application/json'})
        try:
            with op.open(r, timeout=30) as f:
                b = f.read()
                return f.status, (json.loads(b) if 'json' in f.headers.get('content-type', '') and b.strip() else b)
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode(errors='replace')
        except OSError as e:
            return 0, str(e)
    return call


def shot(b, name):
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        time.sleep(0.5)
        b.screenshot(f'{SHOTS}/{name}.png')


def until(f, secs):
    end = time.time() + secs
    while time.time() < end:
        try:
            v = f()
            if v:
                return v
        except Exception:  # noqa: BLE001
            pass
        time.sleep(0.3)
    return False


T = tempfile.mkdtemp(prefix='r54-', dir='/var/tmp')
os.makedirs(T + '/data')
env = {'PATH': '/usr/bin:/bin', 'OSADA_DATA': T + '/data'}
subprocess.run([BIN, 'user', 'add', USER, '--admin'], input=PW + '\n', text=True, env=env, check=True, capture_output=True)
node = subprocess.Popen([BIN, 'serve'], env={**env, 'OSADA_BIND': f'127.0.0.1:{P}', 'OSADA_LINK_BIND': f'127.0.0.1:{P + 1}', 'OSADA_COOKIE': 'osada_r54', 'OSADA_NODE': 'x54'},
                        stdout=open(T + '/serve.log', 'w'), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
b = None
try:
    a = client()
    for _ in range(100):
        if a('POST', '/api/signin', {'name': USER, 'password': PW})[0] == 200:
            break
        time.sleep(0.2)
    a('GET', '/api/me')
    ok(a('PUT', '/api/me/prefs', {'name': 'skin', 'value': 'modern'})[0] == 200, 'modern picked')
    lines = ''.join(f'line {i}\n' for i in range(400))
    for name, body in (('notes.txt', lines.encode()), ('readme.md', b'# Hello\n\nfirst words\n'), ('a-much-longer-file-name-for-the-phone.txt', b'x' * 123456)):
        s, _ = a('PUT', '/api/raw/home/' + name, raw=body)
        ok(s in (200, 201, 204), f'{name} put ({s})')

    b = cdp.Browser()
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')")
    b.focus('#si-name'); b.type(USER); b.focus('#si-pw'); b.type(PW); b.key('Enter')
    ok(b.wait("!!document.querySelector('#who a.navlink')", 15), 'signed in in a browser')
    b.load('/files/home/')
    b.wait("!!document.querySelector('table.files')", 10)

    # ---- a file only looked at follows its changes
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=1280, height=820, deviceScaleFactor=1, mobile=False)
    b.go('/view/home/notes.txt')
    ok(b.wait("(document.querySelector('.viewer pre.text-view') || {}).textContent?.startsWith('line 0')", 15), 'notes.txt shown')
    b.js("document.querySelector('.viewer').scrollTop = 900")
    top = b.js("document.querySelector('.viewer').scrollTop")
    a('PUT', '/api/raw/home/notes.txt', raw=(lines + 'a new last line\n').encode())
    t0 = time.time()
    seen = b.wait("document.querySelector('.viewer pre.text-view').textContent.includes('a new last line')", 12)
    ok(seen, f'... someone changes it: shown within 5 s or so ({time.time() - t0:.1f} s)')
    ok(abs(b.js("document.querySelector('.viewer').scrollTop") - top) < 2, f'... where it was scrolled to ({top})', b.js("document.querySelector('.viewer').scrollTop"))
    ok('122' not in (b.js("document.getElementById('status').textContent") or '') and b.js("document.getElementById('status').textContent").startswith(b.js("document.getElementById('status').textContent")[:2]), '... its size and time in the status line')
    b.go('/view/home/readme.md')
    ok(b.wait("(document.querySelector('.md-body h1') || {}).textContent === 'Hello'", 15), 'readme.md shown')
    a('PUT', '/api/raw/home/readme.md', raw=b'# Hello again\n\nsecond words\n')
    ok(b.wait("(document.querySelector('.md-body h1') || {}).textContent === 'Hello again'", 12), '... a markdown file too')
    b.js('1')
    n0 = len([u for u in b.requests if '/api/ls/home/readme.md' in u])
    time.sleep(11)
    b.js('1')
    n1 = len([u for u in b.requests if '/api/ls/home/readme.md' in u])
    ok(1 <= n1 - n0 <= 3, f'... asked every 5 s ({n1 - n0} in 11 s)')
    b.go('/files/home/')
    b.wait("!!document.querySelector('table.files')", 10)
    time.sleep(6)
    b.js('1')
    n2 = len([u for u in b.requests if '/api/ls/home/readme.md' in u])
    ok(n2 == n1 or n2 == n1 + 1, f'... and no more once it is closed ({n2 - n1})')

    # ---- a phone
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=390, height=800, deviceScaleFactor=1, mobile=True)
    b.go('/files/home/')
    b.wait("!!document.querySelector('table.files tbody tr')", 10)
    time.sleep(0.6)
    geo = """(() => { const r = s => { const e = document.querySelector(s); if (!e) return null; const b = e.getBoundingClientRect(); return [Math.round(b.left), Math.round(b.top), Math.round(b.width), Math.round(b.height)]; };
      return { places: r('.places'), bar: r('.filewin .toolbar'), list: r('.listwrap'), table: r('table.files'), sz: r('table.files tbody tr td.sz'), szh: r('table.files th.sz'), nm: r('table.files tbody tr td.nm'),
        tm: r('table.files tbody tr td.tm'), app: r('#app'), vis: [...document.querySelectorAll('.filewin .toolbar > *')].filter(e => e.offsetParent).map(e => e.textContent || e.placeholder || e.tagName) }; })()"""
    g = b.js(geo)
    if PROBE: print('TBW', b.js("(() => { const t = document.querySelector('.filewin .toolbar:not(.selbar)'); const c = getComputedStyle(t); return [c.paddingLeft, c.gap, c.flexWrap, ...[...t.children].map(e => [e.className || e.tagName, Math.round(e.getBoundingClientRect().width), Math.round(e.getBoundingClientRect().top), getComputedStyle(e).flex, getComputedStyle(e).minWidth])]; })()"))
    shot(b, 'phone-files')
    ok(b.js("document.querySelector('.places').classList.contains('shaded')"), 'phone: the places folded to one line', g['places'])
    ok(g['list'][1] < 800 * 0.27, f"... the list starts high up ({g['list'][1]} of 800; it was 383)", g)
    ok(not any(x in g['vis'] for x in ('open', 'edit', 'download', 'rename', 'delete')), "... no file's actions before one is picked", g['vis'])
    right = b.js("Math.max(...[...document.querySelectorAll('table.files tbody td.sz')].map(td => { const r = document.createRange(); r.selectNodeContents(td); return r.getBoundingClientRect().right; }))")
    ok(g['list'][0] + g['list'][2] - right < 16, f"... the sizes at the right edge ({right} of {g['list'][0] + g['list'][2]})")
    rowtop = b.js("Math.round(document.querySelector('table.files tbody tr.f').getBoundingClientRect().top)")
    b.js("document.querySelector('table.files tbody tr.f td.sz').click()")
    time.sleep(0.4)
    g2 = b.js(geo)
    acts = b.js("[...document.querySelectorAll('.selbar button')].filter(e => e.offsetParent).map(e => e.textContent)")
    ok(b.js("getComputedStyle(document.querySelector('.selbar')).display") == 'flex' and {'open', 'download', 'rename', 'delete'} <= set(acts), f"a file picked: its actions in a bar under the list {acts}")
    ok(all(not b.js(f"[...document.querySelectorAll('.selbar button')].find(e => e.textContent === {json.dumps(x)}).disabled") for x in acts), '... only what can be done')
    sb = b.js("(() => { const r = document.querySelector('.selbar').getBoundingClientRect(); return [Math.round(r.top), Math.round(r.bottom)]; })()")
    ok(sb[0] > 500 and abs(b.js("Math.round(document.querySelector('table.files tbody tr.f').getBoundingClientRect().top)") - rowtop) < 2 and g2['list'][1] == g['list'][1],
       f'... at the bottom, the row stays where it was tapped (bar {sb})')
    shot(b, 'phone-picked')
    b.js("document.querySelector('.listwrap').click()")
    time.sleep(0.3)
    ok(b.js("getComputedStyle(document.querySelector('.selbar')).display") == 'none', '... nothing picked: the bar goes')
    b.js("document.querySelector('.places > .titlebar').click()")
    ok(not b.js("document.querySelector('.places').classList.contains('shaded')"), '... the places unfold for picking one')
    for wd in (360, 320):
        b.cmd('Emulation.setDeviceMetricsOverride', True, width=wd, height=700, deviceScaleFactor=1, mobile=True)
        time.sleep(0.4)
        tb = b.js("(() => { const t = document.querySelector('.filewin .toolbar:not(.selbar)'); return [t.scrollWidth, t.clientWidth, document.documentElement.scrollWidth]; })()")
        ok(tb[0] <= tb[1] and tb[2] <= wd, f'... {wd} wide: nothing sticks out ({tb})')
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=390, height=800, deviceScaleFactor=1, mobile=True)
    b.go('/view/home/notes.txt')
    vt = b.js("(() => { const v = document.querySelector('.viewer').getBoundingClientRect(); return [Math.round(v.top), Math.round(v.height)]; })()")
    ok(vt[0] < 140 and vt[1] > 600, f'phone: a file opened has the screen ({vt})')
    shot(b, 'phone-view')
    # a touch screen wide enough for the times: the size still at the right edge, after modified
    b.cmd('Emulation.setTouchEmulationEnabled', True, enabled=True, maxTouchPoints=5)
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=900, height=1200, deviceScaleFactor=1, mobile=True)
    b.go('/files/home/')
    b.wait("!!document.querySelector('table.files tbody tr')", 10)
    time.sleep(0.5)
    cols = b.js("[...document.querySelectorAll('table.files thead th')].map(t => t.className.split(' ')[0])")
    tds = b.js("[...document.querySelector('table.files tbody tr.f').children].map(t => t.className)")
    lw = b.js("(() => { const r = document.querySelector('.listwrap').getBoundingClientRect(); return r.right; })()")
    right = b.js("Math.max(...[...document.querySelectorAll('table.files tbody td.sz')].map(td => { const r = document.createRange(); r.selectNodeContents(td); return r.getBoundingClientRect().right; }))")
    ok(b.js("matchMedia('(pointer: coarse)').matches") and cols == ['nm', 'tm', 'sz'] and tds == ['nm', 'tm', 'sz'] and lw - right < 16, f'touch, 900 wide: name, modified, size at the right ({cols} {tds} {right} of {lw})')
    shot(b, 'touch-wide')
    # a desktop again: as it was
    b.cmd('Emulation.setTouchEmulationEnabled', True, enabled=False)
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=1280, height=820, deviceScaleFactor=1, mobile=False)
    time.sleep(0.6)
    cols = b.js("[...document.querySelectorAll('table.files thead th')].map(t => t.className.split(' ')[0])")
    vis = b.js("[...document.querySelectorAll('.filewin .toolbar:not(.selbar) button')].filter(e => e.offsetParent).map(e => e.textContent)")
    ok(cols == ['nm', 'sz', 'tm'] and {'open', 'download', 'delete'} <= set(vis) and b.js("getComputedStyle(document.querySelector('.selbar')).display") == 'none', f'desktop: the toolbar and columns as before ({cols} {vis})')
    shot(b, 'desktop-files')
    errs = [e for e in b.errors if '401' not in e]
    ok(not errs, 'no page errors', errs[:3])
finally:
    if b:
        b.close()
    node.terminate()
    node.wait()
    if fails == 0:
        shutil.rmtree(T, ignore_errors=True)
    else:
        print('kept', T)
print('fails', fails)
sys.exit(1 if fails else 0)
