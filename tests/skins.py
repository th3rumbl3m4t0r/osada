"""Round 49 on a throwaway node: the looks. The account's skin (x11, modern, a theme), its rules
(themes only of one's own or shared, sheets that stay inside: no @import, url() only data:),
sharing and unsharing, removing; and the pages in headless Chromium: the modern menu at the left
with its icons, narrowed by its arrow (kept with the account), admin's tabs under admin and beside
the narrow menu, night / day, the settings' look cards and theme editor with its preview, a theme
in use, phones' drawer, the portal's pages in the same look, and back to x11.
    python3 -I tests/skins.py target/release/osada [shots-dir]"""
import http.cookiejar, json, os, shutil, subprocess, sys, tempfile, time, urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

BIN = sys.argv[1]
SHOTS = sys.argv[2] if len(sys.argv) > 2 else None
P = 18946
S = f'http://127.0.0.1:{P}'
cdp.BASE = S
USER, PW = 'x-admin', 'sk-admin-pass-12345'
fails = 0


def ok(cond, what):
    global fails
    print(('ok   ' if cond else 'FAIL ') + what, flush=True)
    if not cond:
        fails += 1


def client():
    op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def call(method, path, body=None, headers=None):
        data = None if body is None else json.dumps(body).encode()
        r = urllib.request.Request(S + path, method=method, data=data, headers={'x-shelf': '1', 'content-type': 'application/json', **(headers or {})})
        try:
            with op.open(r, timeout=30) as f:
                b = f.read()
                ct = f.headers.get('content-type', '')
                return f.status, (json.loads(b) if 'json' in ct and b.strip() else b.decode()), dict(f.headers)
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode(errors='replace'), dict(e.headers)
        except OSError as e:
            return 0, str(e), {}
    return call


def diag(b):
    """what a page that did not come is doing"""
    try:
        return b.js("""(async () => { const t0 = performance.now(); let st;
          try { st = await Promise.race([fetch('/api/me', {credentials: 'same-origin', headers: {'x-shelf': '1'}}).then(r => r.status), new Promise(r => setTimeout(() => r('timeout'), 4000))]); } catch (e) { st = 'err ' + e; }
          const res = performance.getEntriesByType('resource').filter(e => e.responseEnd === 0 || e.duration > 2000).map(e => e.name.replace(location.origin, '') + ' ' + Math.round(e.duration));
          return { me: st, ms: Math.round(performance.now() - t0), sw: !!(navigator.serviceWorker && navigator.serviceWorker.controller), slow: res.slice(0, 8), body: document.body.className, app: document.getElementById('app').innerHTML.slice(0, 120) }; })()""")
    except Exception as e:  # noqa: BLE001
        return str(e)


def shot(b, name):
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        time.sleep(0.5)
        b.screenshot(f'{SHOTS}/{name}.png')


T = tempfile.mkdtemp(prefix='skins-', dir='/var/tmp')
os.makedirs(T + '/data')
env = {'PATH': '/usr/bin:/bin', 'OSADA_DATA': T + '/data'}
subprocess.run([BIN, 'user', 'add', USER, '--admin'], input=PW + '\n', text=True, env=env, check=True, capture_output=True)
node = subprocess.Popen([BIN, 'serve'], env={**env, 'OSADA_BIND': f'127.0.0.1:{P}', 'OSADA_LINK_BIND': f'127.0.0.1:{P + 1}', 'OSADA_COOKIE': 'osada_sk', 'OSADA_NODE': 'xs'},
                        stdout=open(T + '/serve.log', 'w'), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
b = None
try:
    a = client()
    for _ in range(100):
        if a('POST', '/api/signin', {'name': USER, 'password': PW})[0] == 200:
            break
        time.sleep(0.2)
    a('GET', '/api/me')
    s, v, _ = a('POST', '/api/admin/users', {'name': 'bob', 'display': 'Bob', 'ou': 1, 'password': 'bob-pass-123456'})
    bob = client()
    bob('POST', '/api/signin', {'name': 'bob', 'password': 'bob-pass-123456'})
    bob('GET', '/api/me')

    # ---- the account's look
    s, me, _ = a('GET', '/api/me')
    ok(s == 200 and me['skin'] == {'skin': 'x11', 'base': 'x11', 'css': None}, f'x11 is the default ({me.get("skin")})')
    s, v, _ = a('PUT', '/api/me/prefs', {'name': 'skin', 'value': 'modern'})
    s2, me, _ = a('GET', '/api/me')
    ok(s == 200 and me['skin']['base'] == 'modern', f'modern is picked and kept with the account ({me["skin"]})')
    for bad in ('bogus', 't999', 7):
        s, v, _ = a('PUT', '/api/me/prefs', {'name': 'skin', 'value': bad})
        ok(s == 400, f'no skin {bad!r} ({s})')
    s, v, _ = a('PUT', '/api/me/prefs', {'name': 'skin_mode', 'value': 'auto'})
    s2, v2, _ = a('PUT', '/api/me/prefs', {'name': 'sidebar', 'value': 'sideways'})
    ok(s == 200 and s2 == 400, f'night / day / auto and the menu\'s width are settings too ({s} {s2})')

    # ---- themes: what a sheet may say
    for css, why in (('@import url(x.css);', '@import'), ('a { background: url(https://example.com/a.png) }', 'url()'),
                     ('a { background: url(//example.com/a.png) }', 'url()'), ('a { background: \\75 rl(x) }', 'escapes'),
                     ('@font-face { src: "x.woff" }', 'src:'), ('x' * (300 << 10), 'KiB')):
        s, v, _ = a('POST', '/api/themes', {'name': 'bad', 'base': 'modern', 'css': css})
        ok(s == 400 and why in v, f'a sheet with {why} is refused, saying why ({s} {v[:90]})')
    s, v, _ = a('POST', '/api/themes', {'name': '', 'base': 'modern', 'css': ''})
    ok(s == 400, 'a theme needs a name')
    s, v, _ = a('POST', '/api/themes', {'name': 'x', 'base': 'win95', 'css': ''})
    ok(s == 400, 'over x11 or modern only')
    CSS = ('html.skin-modern.theme-night, html.skin-modern.theme-day { --bg: rgb(1, 2, 3); }\n'
           'html.skin-modern [data-ic="files"] { --ic: url("data:image/svg+xml,%3Csvg xmlns=\'http://www.w3.org/2000/svg\' viewBox=\'0 0 24 24\'%3E%3Ccircle cx=\'12\' cy=\'12\' r=\'8\'/%3E%3C/svg%3E"); }')
    s, th, _ = a('POST', '/api/themes', {'name': 'Ink', 'base': 'modern', 'css': CSS})
    ok(s == 200 and th['skin'] == f't{th["id"]}' and th['mine'] and not th['shared'], f'a theme is made ({s} {th})')
    tid = th['id']
    s, css, hd = a('GET', f'/api/themes/{tid}.css')
    ok(s == 200 and css == CSS and hd.get('content-type', '').startswith('text/css') and hd.get('x-content-type-options') == 'nosniff',
       f'its sheet is served as CSS ({s} {hd.get("content-type")})')
    s, _, _ = a('GET', f'/api/themes/{tid}.css', headers={'if-none-match': hd.get('etag', '')})
    ok(s == 304, f'and kept by the browser until it changes ({s})')
    s, v, _ = bob('GET', f'/api/themes/{tid}.css')
    s2, v2, _ = bob('PUT', '/api/me/prefs', {'name': 'skin', 'value': f't{tid}'})
    s3, lst, _ = bob('GET', '/api/themes')
    ok(s == 404 and s2 == 400 and lst['shared'] == [], f'another\'s theme is theirs alone until shared ({s} {s2})')
    s, v, _ = a('PUT', f'/api/themes/{tid}', {'shared': True})
    s2, lst, _ = bob('GET', '/api/themes')
    ok(s == 200 and [t['name'] for t in lst['shared']] == ['Ink'] and lst['shared'][0]['owner'] == USER, f'shared, everyone here sees it ({lst})')
    s, v, _ = bob('PUT', '/api/me/prefs', {'name': 'skin', 'value': f't{tid}'})
    s2, bme, _ = bob('GET', '/api/me')
    ok(s == 200 and bme['skin']['base'] == 'modern' and bme['skin']['css'].startswith(f'/api/themes/{tid}.css?v='), f'and may use it ({bme["skin"]})')
    s, v, _ = bob('PUT', f'/api/themes/{tid}', {'css': ''})
    s2, v2, _ = bob('DELETE', f'/api/themes/{tid}')
    ok(s == 403 and s2 == 403, f'but not change or remove it ({s} {s2})')
    s, full, _ = bob('GET', f'/api/themes/{tid}')
    s2, cp, _ = bob('POST', '/api/themes', {'name': 'Ink (copy)', 'base': full['base'], 'css': full['css']})
    ok(s == 200 and s2 == 200 and cp['mine'], 'a copy of one\'s own can be taken')
    old = bme['skin']['css']
    a('PUT', f'/api/themes/{tid}', {'css': CSS + '\n/* again */'})
    s, bme, _ = bob('GET', '/api/me')
    ok(bme['skin']['css'] != old, f'a change is a new address for the sheet ({old} → {bme["skin"]["css"]})')
    a('PUT', f'/api/themes/{tid}', {'shared': False})
    s, bme, _ = bob('GET', '/api/me')
    ok(bme['skin']['skin'] == 'x11', f'unshared: who used it is back on x11 ({bme["skin"]})')
    bob('DELETE', f'/api/themes/{cp["id"]}')
    s, lst, _ = bob('GET', '/api/themes')
    ok(lst['mine'] == [] and lst['shared'] == [], 'one\'s own copy is removed')
    a('PUT', f'/api/themes/{tid}', {'shared': True})
    a('PUT', '/api/me/prefs', {'name': 'skin_mode', 'value': None})

    # ---- the pages
    b = cdp.Browser()
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=1280, height=820, deviceScaleFactor=1, mobile=False)
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')")
    b.focus('#si-name'); b.type(USER); b.focus('#si-pw'); b.type(PW); b.key('Enter')
    ok(b.wait("!!document.querySelector('#who a.navlink')", 15), 'the admin signs in in a browser')
    b.load('/files/home/')
    ok(b.wait("document.documentElement.classList.contains('skin-modern')", 10), 'the files page comes in the modern look (the account\'s)')
    b.wait("!!document.querySelector('#nav a[data-ic=files]')", 10)
    time.sleep(0.6)
    w = b.js("Math.round(document.getElementById('topbar').getBoundingClientRect().width)")
    left = b.js("Math.round(document.getElementById('app').getBoundingClientRect().left)")
    ok(w == 248 and left >= 248, f'the menu is at the left, the page beside it ({w} px, the page from {left} px)')
    ics = b.js("[...document.querySelectorAll('#nav > a, #who > a, #who > button')].map(a => a.dataset.ic)")
    ok(all(ics) and {'home', 'files', 'search', 'shared', 'links', 'wiki', 'admin', 'settings', 'account', 'logout'} <= set(ics), f'an icon for every entry ({ics})')
    ok(b.js("getComputedStyle(document.querySelector('#nav a[data-ic=search]'), '::before').maskImage.startsWith('url(')"), 'drawn as a mask in the entry\'s colour')
    ok(b.js("document.querySelector('#nav a[data-ic=files]').classList.contains('on')"), 'files is marked as where one is')
    ok(b.js("getComputedStyle(document.body).fontFamily.indexOf('Mono') < 0"), 'a sans-serif for the page')
    shot(b, '1-modern-night')
    b.js("document.querySelector('.sb-toggle').click()")
    time.sleep(0.6)
    w = b.js("Math.round(document.getElementById('topbar').getBoundingClientRect().width)")
    ok(b.js("document.documentElement.classList.contains('sb-narrow')") and w == 68, f'the arrow at the top narrows it to the icons ({w} px)')
    ok(b.js("(() => { const a = document.querySelector('#nav a[data-ic=search]'); const r = a.getBoundingClientRect(); return r.width <= 48; })()"), 'every entry an icon')
    s, me, _ = a('GET', '/api/me')
    ok(me['prefs'].get('sidebar') == 'narrow', f'kept with the account ({me["prefs"]})')
    shot(b, '2-narrow')
    b.load('/admin/users')
    ok(b.wait("!!document.querySelector('#nav .sb-sub a[data-tab=users]')", 15), 'on the admin pages, admin\'s tabs come into the menu')
    ok(b.js("!!document.querySelector('#app > .tabs') && getComputedStyle(document.querySelector('#app > .tabs')).display === 'none'"), 'and the page\'s own row of tabs goes')
    ok(b.js("document.documentElement.classList.contains('skin-modern') && document.documentElement.classList.contains('sb-narrow')"), 'the portal\'s pages have the same look, narrowed too')
    b.js("document.querySelector('#nav a[data-ic=admin]').dispatchEvent(new MouseEvent('mouseenter'))")
    ok(b.wait("getComputedStyle(document.querySelector('#nav .sb-sub')).visibility === 'visible'", 3), 'narrowed, admin\'s tabs come beside the menu while pointed at')
    shot(b, '3-admin-flyout')
    b.js("document.querySelector('#nav a[data-ic=admin]').dispatchEvent(new MouseEvent('mouseleave'))")
    b.js("document.querySelector('.sb-toggle').click()")
    time.sleep(0.5)
    ok(b.js("document.querySelector('#nav .sb-fold').getAttribute('aria-expanded') === 'true' && document.querySelector('#nav .sb-sub').classList.contains('open')"), 'wide, on an admin page, admin is open in place')
    ok(b.js("document.querySelector('#nav .sb-sub a.on') && document.querySelector('#nav .sb-sub a.on').dataset.tab === 'users'"), 'its tab marked')
    b.js("[...document.querySelectorAll('#nav .sb-sub a')].find(a => a.dataset.tab === 'logs').click()")
    ok(b.wait("location.pathname === '/admin/logs' && document.querySelector('#nav .sb-sub a.on') && document.querySelector('#nav .sb-sub a.on').dataset.tab === 'logs'", 10), 'a tab in the menu goes there')
    shot(b, '4-admin-open')
    b.js("document.querySelector('#nav .sb-fold').click()")
    ok(b.wait("!document.querySelector('#nav .sb-sub').classList.contains('open')", 3), 'admin folds away by its arrow')
    b.load('/files/home/')
    b.wait("!!document.querySelector('#nav a[data-ic=admin]')", 10)
    ok(b.wait("!!document.querySelector('#nav .sb-sub a[data-tab=users]')", 5), 'admin\'s tabs are in the menu on the files pages too')
    # night / day
    before = b.js("document.documentElement.classList.contains('theme-night') ? 'night' : 'day'")
    b.js("document.querySelector('.sb-mode').click()")
    after = b.js("document.documentElement.classList.contains('theme-night') ? 'night' : 'day'")
    ok(before != after and b.js("document.querySelector('.sb-mode').dataset.ic") == after, f'night / day from the menu ({before} → {after})')
    bg = b.js("getComputedStyle(document.body).backgroundColor")
    ok(bg in ('rgb(243, 245, 248)', 'rgb(15, 18, 23)'), f'with the modern look\'s colours ({bg})')
    shot(b, '5-modern-day')
    s, me, _ = a('GET', '/api/me')
    ok(me['prefs'].get('skin_mode') == after, f'kept with the account ({me["prefs"].get("skin_mode")})')
    b.js("document.querySelector('.sb-mode').click()")
    # settings: the look
    b.load('/settings')
    ok(b.wait("document.querySelectorAll('.look-card').length === 3", 15), 'settings show a card for x11, modern and the theme')
    ok(b.js("document.querySelector('.look-card.on .look-name').textContent") == 'modern', 'the one in use marked')
    shot(b, '6-settings')
    b.js("[...document.querySelectorAll('.look-card')].find(c => c.textContent.startsWith('Ink')).click()")
    ok(b.wait(f"(document.getElementById('osada-theme') || {{}}).href && document.getElementById('osada-theme').href.includes('/api/themes/{tid}.css')", 10), 'a theme picked: its sheet comes in')
    ok(b.wait("getComputedStyle(document.body).backgroundColor === 'rgb(1, 2, 3)'", 5), 'and changes the page')
    ok(b.js("getComputedStyle(document.querySelector('#nav a[data-ic=files]'), '::before').maskImage.includes('circle')"), 'its own icon for files')
    s, me, _ = a('GET', '/api/me')
    ok(me['skin']['skin'] == f't{tid}', f'kept with the account ({me["skin"]})')
    # writing a theme: the page shows it as it is typed
    b.js("[...document.querySelectorAll('button')].find(x => x.textContent === 'new theme').click()")
    ok(b.wait("!!document.querySelector('textarea.theme-css')", 5), 'new theme opens the editor with a template')
    ok(b.js("document.querySelector('textarea.theme-css').value.includes('html.skin-modern.theme-night')"), 'the template names the variables')
    b.js("const t = document.querySelector('textarea.theme-css'); t.value = 'html.skin-modern.theme-night, html.skin-modern.theme-day { --bg: rgb(9, 8, 7); }'; t.dispatchEvent(new Event('input'))")
    ok(b.wait("getComputedStyle(document.body).backgroundColor === 'rgb(9, 8, 7)' && document.documentElement.dataset.skin === 'preview'", 5), 'the page shows it while written')
    shot(b, '7-editor')
    b.key('Escape')
    ok(b.wait("getComputedStyle(document.body).backgroundColor === 'rgb(1, 2, 3)' && !document.getElementById('osada-theme-preview')", 5), 'cancelled: back to the theme in use')
    # a phone
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=390, height=800, deviceScaleFactor=1, mobile=True)
    b.load('/files/home/')
    b.wait("!!document.querySelector('.sb-burger')", 10)
    time.sleep(0.4)
    ok(b.js("getComputedStyle(document.querySelector('.sb-burger')).display === 'flex' && document.getElementById('topbar').getBoundingClientRect().right <= 0"),
       'on a phone the menu waits behind a button')
    b.js("document.querySelector('.sb-burger').click()")
    time.sleep(0.5)
    ok(b.js("document.documentElement.classList.contains('sb-open') && Math.round(document.getElementById('topbar').getBoundingClientRect().left) === 0"), 'and comes in from the left')
    shot(b, '8-phone')
    b.js("document.querySelector('#nav a[data-ic=search]').click()")
    ok(b.wait("location.pathname === '/search' && !document.documentElement.classList.contains('sb-open')", 5), 'an entry goes there and the menu closes')
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=1280, height=820, deviceScaleFactor=1, mobile=False)
    # every page in the modern look: nothing wider than the window, the menu's entries one under another
    a('PUT', '/api/me/prefs', {'name': 'skin', 'value': 'modern'})
    a('PUT', '/api/me/prefs', {'name': 'sidebar', 'value': 'wide'})
    layout = """(() => { const out = [];
      if (document.documentElement.scrollWidth > innerWidth + 1) out.push('page ' + document.documentElement.scrollWidth);
      const app = document.getElementById('app'); if (app && app.scrollWidth > app.clientWidth + 2 && getComputedStyle(app).overflowX !== 'auto') out.push('app ' + app.scrollWidth);
      const items = [...document.querySelectorAll('#topbar .bar > *, #nav > *, #who > *')].filter(e => e.offsetParent && !e.classList.contains('sb-toggle') && !e.classList.contains('sb-fold') && !e.matches('#nav, #who, .spacer'));
      const tb = document.getElementById('topbar').getBoundingClientRect();
      for (const e of items) { const r = e.getBoundingClientRect(); if (r.right > tb.right + 1) out.push('wide ' + (e.dataset.ic || e.className || e.tagName)); }
      const ents = [...document.querySelectorAll('#nav > a, #who > *')].filter(e => e.offsetParent).map(e => e.getBoundingClientRect());
      for (let i = 1; i < ents.length; i++) if (ents[i].top < ents[i - 1].bottom - 1) out.push('overlap ' + i);
      const t = document.querySelector('.sb-toggle'), pt = document.querySelector('#nav a.portal');
      if (t && pt) { const r1 = t.getBoundingClientRect(), r2 = pt.getBoundingClientRect(); const range = document.createRange(); range.selectNodeContents(pt); const tr = range.getBoundingClientRect(); if (Math.min(tr.right, r2.right) > r1.left && r1.bottom > r2.top && r1.top < r2.bottom) out.push('arrow over the name'); }
      return out; })()"""
    for path, ready in (('/', "document.querySelector('#nav a.portal')"), ('/chat', "document.querySelector('.chat')"), ('/calendar', "document.querySelector('#app *')"),
                        ('/contacts', "document.querySelector('#app *')"), ('/account', "document.querySelector('#app *')"), ('/files/home/', "document.querySelector('table.files')"),
                        ('/search', "document.querySelector('#app *')"), ('/shared', "document.querySelector('#app .win')"), ('/links', "document.querySelector('#app .win')"),
                        ('/wiki', "document.querySelector('#app .win')"), ('/settings', "document.querySelector('.look-card')"), ('/admin/users', "document.querySelector('#app table')"),
                        ('/admin/logs', "document.querySelector('#app *')")):
        for narrow in (False, True):
            b.load(path)
            b.wait(f"!!({ready}) && document.documentElement.classList.contains('skin-modern')", 15)
            if narrow != b.js("document.documentElement.classList.contains('sb-narrow')"):
                b.js("document.querySelector('.sb-toggle').click()")
            time.sleep(0.45)
            bad = b.js(layout)
            ok(bad == [], f'{path} {"narrow" if narrow else "wide"}: laid out ({bad})')
        if path in ('/', '/chat', '/calendar'):
            shot(b, 'p-' + (path.strip('/').replace('/', '-') or 'portal'))
    a('PUT', '/api/me/prefs', {'name': 'sidebar', 'value': 'wide'})
    # signed out: only the controls, at the top right
    c2 = cdp.Browser()
    try:
        c2.load('/signin')
        c2.js("localStorage.setItem('osada.skin', JSON.stringify({skin: 'modern', base: 'modern', sidebar: 'wide'}))")
        c2.load('/signin')
        c2.wait("!!document.querySelector('#si-name')", 10)
        time.sleep(0.4)
        ok(c2.js("document.documentElement.classList.contains('skin-modern') && document.documentElement.classList.contains('sb-empty') && document.getElementById('topbar').getBoundingClientRect().width < 400"),
           'signed out in the modern look: no menu, the controls at the top right')
        ok(c2.js("Math.round(document.querySelector('#si-name').getBoundingClientRect().left) > 300"), 'the sign-in in the middle')
        if SHOTS:
            time.sleep(0.4); c2.screenshot(f'{SHOTS}/0-signin.png')
    finally:
        c2.close()
    # the pages use the whole width, in both looks (Round 49b)
    full = """(() => { const app = document.getElementById('app'); const cs = getComputedStyle(app);
      const inner = app.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
      const wins = [...app.querySelectorAll('.win, .tabs, .wiki-view')].filter(w => w.offsetParent && !w.closest('.dlg-back, .pop-back') && !w.matches('.narrow, .signin'));
      if (!wins.length) return 'nothing';
      const w = Math.max(...wins.map(x => x.getBoundingClientRect().width));
      return w >= inner - 4 ? 'ok' : Math.round(w) + ' of ' + Math.round(inner); })()"""
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=1900, height=900, deviceScaleFactor=1, mobile=False)
    for skin in ('modern', 'x11'):
        a('PUT', '/api/me/prefs', {'name': 'skin', 'value': skin})
        for path, ready in (('/settings', "document.querySelector('.look-card')"), ('/shared', "document.querySelector('#app .win')"), ('/links', "document.querySelector('#app .win')"),
                            ('/wiki', "document.querySelector('#app .win')"), ('/admin/users', "document.querySelector('#app table')"), ('/account', "document.querySelector('#app .win')")):
            b.load(path)
            b.wait(f"!!({ready}) && document.documentElement.classList.contains('skin-{skin}')", 15)
            time.sleep(0.3)
            r = b.js(full)
            ok(r == 'ok', f'{path} in {skin}: from side to side ({r})' + ('' if r != 'nothing' else f' {diag(b)}'))
        # the query's results: as wide as the page, a sideways scrollbar above them when wider
        b.load('/admin/query')
        b.wait("!!document.querySelector('textarea.ql')", 15)
        b.js("(() => { const t = document.querySelector('textarea.ql'); t.value = 'dataset = http | limit 50'; t.dispatchEvent(new Event('input')); })()")
        b.js("[...document.querySelectorAll('button')].find(x => x.textContent.trim() === 'run').click()")
        got = b.wait("document.querySelector('#ql-out .gridscroll') ? 'yes' : (document.querySelector('#ql-out') && document.querySelector('#ql-out').textContent.slice(0, 80))", 15)
        if got == 'yes':
            w = b.js("(() => { const g = document.querySelector('#ql-out .gridscroll'), box = g.closest('.win') || document.getElementById('app'); return Math.round(g.getBoundingClientRect().width) + ' of ' + Math.round(box.clientWidth); })()")
            x, y = [int(v) for v in w.split(' of ')]
            ok(x >= y - 40, f'query results in {skin}: from side to side, in their window ({w})')
            b.js("document.querySelector('#ql-out .gridscroll').style.maxWidth = '400px'; window.dispatchEvent(new Event('resize'))")
            ok(b.wait("(() => { const t = document.querySelector('#ql-out .topscroll'); return t && !t.hidden && t.nextElementSibling.classList.contains('gridscroll'); })()", 5),
               f'and a sideways scrollbar above them when wider ({skin})')
            b.js("(() => { const t = document.querySelector('#ql-out .topscroll'); t.scrollLeft = 120; t.dispatchEvent(new Event('scroll')); })()")
            ok(b.wait("document.querySelector('#ql-out .gridscroll').scrollLeft > 0", 3), f'which moves the results ({skin})')
        else:
            ok(False, f'query results in {skin} ({got})')
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=1280, height=820, deviceScaleFactor=1, mobile=False)
    a('PUT', '/api/me/prefs', {'name': 'skin', 'value': 'modern'})
    # back to x11
    b.load('/settings')
    b.wait("document.querySelectorAll('.look-card').length === 3", 15)
    b.js("[...document.querySelectorAll('.look-card')].find(c => c.querySelector('.look-name').textContent === 'x11').click()")
    ok(b.wait("document.documentElement.classList.contains('skin-x11') && !document.getElementById('osada-theme') && !document.querySelector('.sb-toggle')", 10), 'back to x11: its look, no menu at the left')
    ok(b.js("getComputedStyle(document.body).fontFamily.includes('DejaVu Sans Mono')") and b.js("Math.round(document.getElementById('topbar').getBoundingClientRect().width) > 1000"), 'the line of menus at the top again')
    shot(b, '9-x11')
    # another tab's change is followed
    b.load('/files/home/')
    a('PUT', '/api/me/prefs', {'name': 'skin', 'value': 'modern'})
    b.load('/files/home/')
    got = b.wait("document.documentElement.classList.contains('skin-modern')", 10)
    ok(got, 'a look picked elsewhere comes with the next page' + ('' if got else ' (' + str(diag(b)) + ')'))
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
