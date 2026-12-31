"""Round 66: osada attacked from every side a tester would try, on a throwaway node of its own (port
18930, data in /var/tmp). Each check says what must not work; FAIL = it does.

    python3 -I tests/sec_r66.py target/release/osada [part ...]

Parts: routes rights sites shares signin floods links rooms (all by default)."""
import http.client, os, re, socket, sys, threading, urllib.parse
HERE = os.path.dirname(os.path.realpath(__file__))
# the clients and helpers of Round 55's
exec(open(HERE + '/sec_r55.py').read().split('\nT = tempfile')[0].split('"""', 2)[2])
WANT = set(sys.argv[2:]) or {'routes', 'rights', 'sites', 'shares', 'signin', 'floods', 'links', 'rooms'}

T = tempfile.mkdtemp(prefix='sec66-', dir='/var/tmp')
os.makedirs(T + '/data')
env = {'PATH': '/usr/bin:/bin', 'OSADA_DATA': T + '/data'}
subprocess.run([BIN, 'user', 'add', USER, '--admin'], input=PW + '\n', text=True, env=env, check=True, capture_output=True)
node = subprocess.Popen([BIN, 'serve'], env={**env, 'OSADA_BIND': f'127.0.0.1:{P}', 'OSADA_LINK_BIND': f'127.0.0.1:{P + 1}', 'OSADA_COOKIE': 'osada_s', 'OSADA_NODE': 'xs'},
                        stdout=open(T + '/serve.log', 'w'), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)


def routes():
    """Every path of the source, with its methods."""
    out = {}
    src = HERE + '/../src'
    for d, _, fs in os.walk(src):
        for f in fs:
            if f.endswith('.rs') and f not in ('maillog.rs',):
                t = open(os.path.join(d, f)).read().split('#[cfg(test)]')[0]
                for m in re.finditer(r'\.route\(\s*"(/[^"]*)",\s*(.*)', t):
                    ms = re.findall(r'\b(get|post|put|delete|patch|any|options|head)\(', m[2]) or ['any']
                    out.setdefault(m[1], set()).update(['get', 'post', 'put', 'delete'] if 'any' in ms else ms)
    assert len(out) > 200, f'the source is not next to the tests: {len(out)} paths'
    return out


def fill(p):
    v = {'loc': 'home', 'path': 'secret.txt', 'id': '1', 'name': 'x', 'token': 'nope', 'hash': 'a' * 64}
    return re.sub(r'\{\*?([a-z_]+)\}', lambda m: v.get(m[1], '1'), p)


def person(name, ou=1, pw=None):
    pw = pw or f'{name}-pass-123456'
    for _ in range(50):
        s, r = a('POST', '/api/admin/users', {'name': name, 'display': name, 'ou': ou, 'password': pw})
        if s == 200 or 'does not exist yet' not in str(r):
            break
        time.sleep(0.3)     # a new OU's directory is a moment away
    assert s == 200, (name, s, r)
    c = client()
    s, r = c('POST', '/api/signin', {'name': name, 'password': pw})
    assert s == 200, (name, s, r)
    c('GET', '/api/me')
    return c


def ids(table='users'):
    s, us = a('POST', f'/api/admin/table/{table}', {'limit': 200, 'params': {}})
    return {r['name']: r['id'] for r in us['rows']}


def grant(user, role, scope):
    s, r = a('POST', '/api/admin/grants', {'scope': scope, 'role': role, 'subject': {'kind': 'user', 'id': ids()[user]}})
    assert s == 200, (user, role, s, r)


def ask(c, method, path, body=None, shelf=True, wait=4):
    """One request of a client's (its cookies), not waiting for what streams: status, what came."""
    h = {'content-type': 'application/json', 'connection': 'close', **({'x-shelf': '1'} if shelf else {})}
    if c is not None:
        h['cookie'] = COOKIES[c]
    k = http.client.HTTPConnection('127.0.0.1', P, timeout=wait)
    try:
        k.request(method, path, None if body is None else json.dumps(body).encode(), h)
        r = k.getresponse()
        try:
            return r.status, r.read(4000)
        except OSError:
            return r.status, b'(streams)'
    except (OSError, http.client.HTTPException) as e:
        return (-1 if isinstance(e, TimeoutError) else 0), str(e).encode()
    finally:
        k.close()


def cookie_of(name, pw):
    k = http.client.HTTPConnection('127.0.0.1', P, timeout=20)
    k.request('POST', '/api/signin', json.dumps({'name': name, 'password': pw}), {'content-type': 'application/json', 'x-shelf': '1'})
    return k.getresponse().headers['set-cookie'].split(';')[0]


COOKIES = {}


def raw_http(data, wait=5):
    s = socket.create_connection(('127.0.0.1', P), timeout=wait)
    s.sendall(data)
    out = b''
    try:
        while True:
            b = s.recv(65536)
            if not b:
                break
            out += b
    except OSError:
        pass
    s.close()
    return out


# what these take, so that it is the right that is missing and not a field
SHAPES = {
    '/api/admin/modules/matrix': '?id=app:x', '/api/admin/web/file': '?site=x&path=index.html', '/api/module/v1/users': '?ou=1',
    '/api/admin/backups': [], '/api/admin/handover': {'collection': 'x', 'to': 'xs'}, '/api/admin/logs/chain': {'sid': 'x'}, '/api/admin/logs/ql': {'q': 'dataset = auth', 'from': 0, 'to': 1},
    '/api/admin/logs/values': {'dataset': 'auth', 'field': 'user', 'from': 0, 'to': 1}, '/api/admin/modules/follow': {'id': 'app:x', 'on': True, 'perms': []}, '/api/admin/nodes/disk': {'node': 'xs', 'device': 'sda', 'label': 'x', 'fs': 'xfs', 'confirm': 'sda'},
    '/api/admin/nodes/exposure': {'node': 'xs'}, '/api/admin/nodes/withdraw-key': {'node': 'xs', 'kid': 'x'}, '/api/admin/rules/test': {'query': 'dataset = auth', 'name': 'x', 'severity': 'low', 'window': '1m', 'every': '1m', 'suppress': '1m'}, '/api/admin/settings': {'logs': {}},
    '/api/admin/users/bulk': {'selection': {'ids': ['x']}, 'action': {'kind': 'disable'}}, '/api/admin/users/end-session': {'sid': 'x', 'user': 'x', 'id': 'x'}, '/api/admin/web/files': {'site': 'x', 'op': 'list', 'path': ''},
    '/api/admin/never-ban': {'list': []}, '/api/admin/rules/{name}': {'query': 'dataset = auth', 'name': 'x', 'severity': 'low', 'window': '1m', 'every': '1m', 'suppress': '1m'}, '/api/admin/storages/{name}': {'kind': 's3', 'endpoint': 'https://x', 'bucket': 'x', 'region': 'x', 'access_key': 'x', 'secret': {'secret_key': 'x'}},
}


def part_routes():
    print('== every route, by nobody and by a plain user')
    # what anybody may ask: signing in, what a public link gives, the pages themselves
    open_ = re.compile(r'^/(s/|static|signin|favicon|\.well-known/|oidc/|healthz|sw\.js|web/|dav|c/|$)|^/api/(signin|login|signout|logout|me$|account$|v1/|fed/|desktop/)')
    rs = routes()
    info(f'{len(rs)} paths, {sum(len(m) for m in rs.values())} calls')
    bad, crash = [], []
    COOKIES['plain'] = cookie_of('plain', 'plain-pass-123456')
    for p, ms in sorted(rs.items()):
        for m in sorted(ms):
            if p in ('/api/signout', '/api/logout') or m in ('options', 'head'):
                continue
            for body in ({}, {'loc': 'home', 'path': 'secret.txt', 'id': uid, 'user': uid, 'name': 'x', 'group': 'x', 'member': True}):
                s, b = ask(None, m.upper(), fill(p), None if m == 'get' else body)
                if p.startswith('/api/') and s == 200 and not open_.match(p):
                    bad.append(f'{m.upper()} {p}: {b[:80]!r}')
                if s in (0, 500):
                    crash.append(f'nobody {m.upper()} {p}: {s} {b[:80]!r}')
                if m == 'get':
                    break
    ok(not bad, f'nobody gets a 200 of the API without signing in ({len(bad)}: {bad[:12]})')
    s, b = ask('plain', 'GET', '/api/me')
    ok(s == 200 and b'plain' in b, f'(the plain user is signed in: {s})')
    vague, clear = {}, set()
    # things a plain user may read of /api/admin (empty for them) are none
    bad = []
    admin = re.compile(r'^/api/(admin/|users|oidc/|backup|files/stores|files/service|federation|mail/users|module/|edge|repl|sizes/all)')
    for p, ms in sorted(rs.items()):
        for m in sorted(ms):
            if p in ('/api/signout', '/api/logout', '/api/account/end-session', '/api/account/password') or m in ('options', 'head'):
                continue
            for body in ({}, {'loc': 'home', 'path': 'secret.txt', 'id': uid, 'user': uid, 'name': 'x', 'group': 'x', 'member': True, 'ou': 1, 'scope': 1, 'role': 'admin', 'subject': {'kind': 'user', 'id': uid},
                              'module': 'files', 'site': 'x', 'action': 'restart', 'display': 'x', 'password': 'taken-over-12345', 'addr': '203.0.113.9', 'until': 0, 'to': 'xs', 'names': ['x'], 'enabled': False}):
                s, b = ask('plain', m.upper(), fill(p), None if m == 'get' else body)
                if s == 200 and admin.match(p):
                    bad.append(f'{m.upper()} {p}: {b[:100]!r}')
                if admin.match(p) and s not in (401, 403, 404):
                    vague[f'{m.upper()} {p}'] = (s, b[:110].decode(errors='replace'))
                elif admin.match(p):
                    clear.add(f'{m.upper()} {p}')
                if s in (0, 500):
                    crash.append(f'plain {m.upper()} {p}: {s} {b[:80]!r}')
                if m == 'get':
                    break
    ok(not bad, f'a plain user gets a 200 of no administration call ({len(bad)}: {bad[:12]})')
    pl = a('GET', '/api/admin/overview')[1]['placement']
    st = a('GET', '/api/admin/overview')[1].get('settings')
    for p, b in {**SHAPES, '/api/admin/placement': pl, '/api/admin/settings': st or {'logs': {}}}.items():
        for m in sorted(rs.get(p, ())):
            s, r = ask('plain', m.upper(), fill(p) + (b if isinstance(b, str) else ''), None if m == 'get' else b)
            if s in (401, 403, 404):
                clear.add(f'{m.upper()} {p}')
            elif s != 405:
                vague[f'{m.upper()} {p}'] = (s, r[:110].decode(errors='replace'))
                if s == 200 and p != '/api/admin/placement':
                    bad.append(f'{m.upper()} {p}: {r[:100]!r}')
    ok(not bad, f'nor with all the fields ({bad})')
    for k, v in sorted(vague.items()):
        if k not in clear:
            info(f'not said no to a plain user in so many words: {k}: {v}')
    ok(not crash, f'no call ends in a 500 or a closed connection ({len(crash)}: {crash[:12]})')
    s, _ = client()('POST', '/api/signin', {'name': USER, 'password': PW})
    ok(s == 200, f'the administrator signs in with the password they had ({s})')
    ok(alive(), 'the node is alive')
    # state changes need the header a foreign page cannot send
    bad = []
    for p, ms in sorted(rs.items()):
        for m in sorted(ms - {'get', 'options', 'head'}):
            if not p.startswith('/api/') or re.match(r'^/api/(v1/|fed/|signout|logout|edit/|module/|account/end)', p):
                continue
            s, b = ask('plain', m.upper(), fill(p), {'loc': 'home', 'path': 'forged', 'name': 'forged'}, shelf=False)
            if s == 200:
                bad.append(f'{m.upper()} {p}')
    ok(not bad, f'no change without X-Shelf, which a foreign page cannot send ({bad})')


def part_rights():
    print('== rights: a role in one OU')
    pl = a('GET', '/api/admin/overview')[1]['placement']
    pl['ous']['50'] = {**pl['ous']['1'], 'name': 'branch', 'parent': 1, 'links': {}}
    pl['ous']['51'] = {**pl['ous']['1'], 'name': 'other', 'parent': 1, 'links': {}}
    s, r = a('POST', '/api/admin/placement', pl)
    ok(s == 200, f'(two OUs made: {s} {str(r)[:100]})')
    ua, clerk, boss2, oua, sec, infra = (person(n, 50) for n in ('ua', 'clerk', 'boss2', 'oua', 'sec', 'infra'))
    grant('ua', 'user-admin', 50)
    grant('boss2', 'admin', 1)
    grant('oua', 'ou-admin', 50)
    grant('sec', 'security-admin', 50)
    grant('infra', 'infrastructure-admin', 1)
    i = ids()
    s, _ = ua('POST', '/api/admin/users/update', {'id': i['clerk'], 'password': 'clerk-new-pass-1234'})
    ok(s == 200, f'(a user administrator sets the password of who has no roles: {s})')
    for who in ('boss2', 'infra', 'sec'):
        s, r = ua('POST', '/api/admin/users/update', {'id': i[who], 'password': 'taken-over-12345'})
        ok(s != 200, f'a user administrator of an OU cannot set the password of {who}, who has more rights ({s})')
    s, r = ua('POST', '/api/admin/users/update', {'id': i['boss2'], 'disabled': True})
    ok(s != 200, f'nor disable them ({s})')
    s, r = ua('POST', '/api/admin/users/bulk', {'selection': {'ids': [i['boss2']]}, 'action': {'kind': 'disable'}})
    time.sleep(1)
    s2, _ = client()('POST', '/api/signin', {'name': 'boss2', 'password': 'boss2-pass-123456'})
    ok(s2 == 200, f'nor in bulk ({s} {str(r)[:80]}; they sign in: {s2})')
    s, r = ua('POST', '/api/admin/users/reset-totp', {'id': i['boss2']})
    ok(s != 200, f'nor take off their second factor ({s})')
    # a group with a role: who puts people in it must be able to give the role
    a('POST', '/api/admin/groups', {'name': 'bosses', 'display': 'b', 'ou': 50})
    gs = ids('groups')
    a('POST', '/api/admin/grants', {'scope': 1, 'role': 'admin', 'subject': {'kind': 'group', 'id': gs['bosses']}})
    s, r = ua('POST', '/api/admin/groups/member', {'group': gs['bosses'], 'user': i['ua'], 'member': True})
    ok(s != 200, f'a user administrator cannot put themselves in a group that has a higher role ({s} {str(r)[:80]})')
    s, r = ua('POST', '/api/admin/grants', {'scope': 50, 'role': 'admin', 'subject': {'kind': 'user', 'id': i['ua']}})
    ok(s != 200, f'nor grant themselves one ({s})')
    s, r = ua('POST', '/api/admin/users', {'name': 'elsewhere', 'display': '', 'ou': 51, 'password': 'elsewhere-12345'})
    ok(s != 200, f'nor make users in another OU ({s})')

    print('== node control, part by part')

    def change(who, what, f):
        p = json.loads(json.dumps(a('GET', '/api/admin/overview')[1]['placement']))
        before = json.dumps(p, sort_keys=True)
        f(p)
        s, r = who('POST', '/api/admin/placement', p)
        now = json.dumps(a('GET', '/api/admin/overview')[1]['placement'], sort_keys=True)
        ok(now == before, f'{what} ({s} {str(r)[:90]})')
        if now != before:
            a('POST', '/api/admin/placement', json.loads(before))

    for n, c in (('an OU administrator', oua), ('a security administrator', sec), ('a user administrator', ua), ('a plain user', clerk)):
        base = a('GET', '/api/admin/overview')[1]['placement']
        me = next(iter(base['nodes']))
        for k in sorted(set(base) - {'ous'} | {'certs', 'web', 'web_ou', 'link_rules', 'storage_groups', 'files_service'}):
            def f(p, k=k):
                v = p.get(k)
                p[k] = ({'certs': {'x': {'names': ['evil.example'], 'issuer': me, 'copies': []}}, 'web': {'authority': me}, 'web_ou': 50, 'link_rules': [{'a': me, 'b': 'other', 'use': 'off'}], 'files_service': {'mode': 'nearest', 'nodes': [me], 'every_ms': 5000, 'fails': 3, 'passes': 2},
                         'storage_groups': {'g': {'data': 1, 'parity': 0, 'nodes': [me]}},
                         'defaults': (v or [])[:-1] if isinstance(v, list) else {}, 'default_secrets': ['gone'], 'modules': {'files': {'kind': 'files', 'title': 'moved', 'node': 'gone'}}, 'nodes': {}}.get(k)
                        or ({} if isinstance(v, dict) else [] if isinstance(v, list) else 'x' if isinstance(v, str) else not v if isinstance(v, bool) else (v or 0) + 7))
            change(c, f'{n} cannot change node control\'s {k}', f)

        def site(what, **kw):
            m = {'kind': 'web', 'title': '', 'node': me, 'site': {'names': ['leak.example'], 'exposed_on': [], 'ou': 50, 'content': {'kind': 'static'}, **kw}}
            change(c, f'{n} cannot make {what}', lambda p: p['modules'].update(leak=m))
        site('a site of a user\'s folder', content={'kind': 'static', 'link': {'user': USER, 'path': '/'}})
        site('a site of a public link\'s folder', content={'kind': 'static', 'link': {'share': 'x', 'path': '/'}})
        site('a site of a container', content={'kind': 'container', 'image': 'docker.io/library/nginx:1', 'port': 80})
        site('a job', content={'kind': 'job', 'image': 'docker.io/library/nginx:1', 'schedule': '* * * * *'})
        site('a site of a service in the network', content={'kind': 'upstream', 'url': 'http://127.0.0.1:18930'})
        site('a site with a route into the network', routes=[{'prefix': '/x/', 'upstream': 'http://127.0.0.1:18930'}])
        site('a site on osada\'s own names', under_web=True, open=True)
        if c is not oua:     # (theirs to make, D-U28)
            site('a site on an edge', exposed_on=[me])
        change(c, f'{n} cannot make a proxy', lambda p: p['modules'].update(leak={'kind': 'proxy', 'title': '', 'node': me, 'host': 'x.example', 'upstream': 'http://127.0.0.1:1'}))
        change(c, f'{n} cannot move the OU elsewhere', lambda p: p['ous']['50'].update(parent=51))
        change(c, f'{n} cannot turn the root\'s tier 0', lambda p: p['ous']['1'].update(tier0=not p['ous']['1']['tier0']))
        change(c, f'{n} cannot place the root\'s domains', lambda p: p['ous']['1'].update(links={'mail': {'node': me, 'enforced': True}}))


def part_sites():
    print('== sites')
    base = a('GET', '/api/admin/overview')[1]['placement']
    p = json.loads(json.dumps(base))
    me = next(iter(p['nodes']))
    for n, fails_ in (('fine', False), ('actions', True)):
        p['modules'] = {**base['modules'], n: {'kind': 'web', 'title': '', 'node': me, 'site': {'names': ['s.example'], 'exposed_on': [], 'content': {'kind': 'static'}}}}
        s, r = a('POST', '/api/admin/placement', p)
        ok((s != 200) == fails_, f'no site is named actions, the folder the root agent takes its orders from ({n}: {s} {str(r)[:120]})')
    s, r = a('POST', '/api/admin/web/files', {'site': 'actions', 'path': 'x.json', 'op': 'write', 'content': '{}'})
    ok(s != 200, f'nor are files written there ({s} {str(r)[:80]})')
    s, r = a('POST', '/api/admin/placement', base)


def part_shares():
    print('== shares, groups, WebDAV')
    a('POST', '/api/admin/groups', {'name': 'crew', 'display': 'crew', 'ou': 1})
    g = 'g' + ids('groups')['crew']
    m1, m2, ext = person('m1'), person('m2'), person('ext')
    i = ids()
    for u in ('m1', 'm2'):
        a('POST', '/api/admin/groups/member', {'group': g[1:], 'user': i[u], 'member': True})
    # M: a group's folder and one's own home have the same names
    m1('POST', '/api/mkdir', {'loc': g, 'path': 'Reports'})
    m1('POST', '/api/mkdir', {'loc': 'home', 'path': 'Reports'})
    m1('PUT', '/api/raw/home/Reports/a.txt', b'home')
    m1('PUT', f'/api/raw/{g}/Reports/a.txt', b'group')
    s, sh = m1('POST', '/api/shares', {'loc': 'home', 'path': 'Reports', 'user': 'ext', 'write': False})
    s, gsh = m1('POST', '/api/shares', {'loc': g, 'path': 'Reports', 'user': 'ext', 'write': False})
    s, gl = m1('POST', '/api/links', {'loc': g, 'path': 'Reports'})
    s0, _ = ext('GET', f"/api/raw/s{gsh['id']}/a.txt", raw=True)[:2]
    s, r = m1('POST', '/api/rm', {'loc': g, 'paths': ['Reports']})
    s1, b, _ = ext('GET', f"/api/raw/s{sh['id']}/a.txt", raw=True)
    ok(s == 200 and s1 == 200, f'deleting a folder of the group leaves the share of one\'s own of the same name ({s}, {s1})')
    m2('POST', '/api/mkdir', {'loc': g, 'path': 'Reports'})
    m2('PUT', f'/api/raw/{g}/Reports/a.txt', b'new and not shared')
    s, b, _ = ext('GET', f"/api/raw/s{gsh['id']}/a.txt", raw=True)
    ok(s0 == 200 and b'not shared' not in b, f'a share of a deleted group folder does not open the next one of that name ({s0}, {s})')
    s, b, _ = client()('GET', f"/s/{gl['token']}/raw/a.txt", raw=True)
    ok(b'not shared' not in b, f'nor does a public link ({s})')
    # N: over the folder it is in
    pw = m1('POST', '/api/account/dav-passwords', {'name': 'x'})[1]['password']
    dav('MKCOL', '/dav/~home/box', 'm1', pw)
    dav('MKCOL', '/dav/~home/box/in', 'm1', pw)
    dav('PUT', '/dav/~home/box/in/f', 'm1', pw, b'keep me')
    for how in ('MOVE', 'COPY'):
        s, b = dav(how, '/dav/~home/box/in', 'm1', pw, None, {'destination': f'{S}/dav/~home/box', 'overwrite': 'T'})
        s2, b2 = dav('GET', '/dav/~home/box/in/f', 'm1', pw)
        ok(b2 == b'keep me', f'WebDAV {how} of a folder over the one it is in loses nothing ({s}, {s2})')
    s, b, _ = m1('GET', '/api/calendar/x', raw=True)


def part_links():
    print('== links a container left in a folder')
    m = person('box')
    m('POST', '/api/mkdir', {'loc': 'home', 'path': 'Music'})
    home = f'{T}/data/users/box/Music'
    open(T + '/data/marker.txt', 'w').write('OSADA-PRIVATE')
    os.symlink(T + '/data/marker.txt', home + '/leak.txt')
    os.symlink(T + '/data/marker.txt', home + '/leak.jpg')
    os.symlink(T + '/data', home + '/all')
    os.symlink('../../' + USER, home + '/boss')
    a('PUT', '/api/raw/home/secret.txt', b'admin secret')
    pw = m('POST', '/api/account/dav-passwords', {'name': 'x'})[1]['password']
    tok = m('POST', '/api/links', {'loc': 'home', 'path': 'Music'})[1]['token']
    for f in ('leak.txt', 'all/marker.txt', 'boss/secret.txt'):
        got = [m('GET', f'/api/raw/home/Music/{f}', raw=True)[1], dav('GET', f'/dav/~home/Music/{f}', 'box', pw)[1], client()('GET', f'/s/{tok}/raw/{f}', raw=True)[1],
               m('GET', f'/api/ls/home/Music/{os.path.dirname(f)}', raw=True)[1] if '/' in f else b'']
        ok(not any(x in y for x in (b'OSADA-PRIVATE', b'admin secret', b'marker.txt') for y in got), f'Music/{f}, a link out of the home, gives nothing ({[g[:40] for g in got]})')
    m('PUT', '/api/raw/home/Music/all/planted.txt', b'x')
    m('PUT', '/api/raw/home/Music/leak.txt', b'overwritten')
    ok(not os.path.exists(T + '/data/planted.txt') and open(T + '/data/marker.txt').read() == 'OSADA-PRIVATE', 'nor is anything written through one')
    m('POST', '/api/rm', {'loc': 'home', 'paths': ['Music/all/marker.txt', 'Music/all']})
    ok(os.path.exists(T + '/data/marker.txt'), 'nor removed')
    os.mkfifo(home + '/pipe')
    t = time.time()
    s, _, _ = m('GET', '/api/raw/home/Music/pipe', raw=True)
    ok(s != 200 and time.time() - t < 5, f'a pipe is not waited for ({s})')


def try_from(ip, name, pw, path='/api/signin'):
    """A sign-in from another address (127.0.0.0/8 is all this machine's)."""
    k = http.client.HTTPConnection('127.0.0.1', P, timeout=30, source_address=(ip, 0))
    k.request('POST', path, json.dumps({'name': name, 'username': name, 'password': pw}), {'content-type': 'application/json', 'x-shelf': '1'})
    r = k.getresponse()
    b = r.read()
    k.close()
    return r.status, b


def part_signin():
    print('== signing in')
    person('victim')
    n = sum(try_from('127.0.0.10', 'victim', f'guess-{k}')[0] != 429 for k in range(40))
    ok(n <= 10, f'ten passwords are tried on an account from one address, then it is refused ({n} of 40 looked at)')
    s, b = try_from('127.0.0.10', 'victim', 'victim-pass-123456', '/api/login')
    ok(s == 429, f'the old sign-in counts with the new one ({s})')
    s, b = try_from('127.0.0.11', 'victim', 'victim-pass-123456')
    ok(s == 200, f'the person themselves gets in from another ({s})')
    n = sum(try_from('127.0.0.12', f'nobody{k}', 'x')[0] != 429 for k in range(120))
    ok(n <= 60, f'nor are 120 accounts tried from one address ({n} looked at)')
    n = sum(try_from(f'127.0.1.{k}', 'victim', f'guess-{k}-{q}')[0] != 429 for k in range(40) for q in range(8))
    ok(n <= 200, f'nor one account from 40 addresses, 320 times ({n} looked at)')
    # who is not there takes as long and says the same
    person('there')
    def took(name, ip):
        t = []
        for k in range(6):
            t0 = time.time()
            r = try_from(ip, name, 'wrong-password-1')
            t.append(time.time() - t0)
        return sorted(t)[2], r
    (t1, r1), (t2, r2) = took('there', '127.0.0.13'), took('not-there', '127.0.0.14')
    ok(r1 == r2 and 0.5 < t1 / t2 < 2, f'an account that is not there answers the same, as fast ({t1 * 1000:.0f} and {t2 * 1000:.0f} ms, {r1} {r2})')
    # a new password ends the other sessions
    w = person('mover')
    w('POST', '/api/account/dav-passwords', {'name': 'x'})
    other = client()
    other('POST', '/api/signin', {'name': 'mover', 'password': 'mover-pass-123456'})
    s0, _ = other('GET', '/api/account')
    s, r = w('POST', '/api/account/password', {'old': 'mover-pass-123456', 'new': 'mover-other-123456'})
    ok(s == 200 and isinstance(r, dict) and (r.get('kept') or {}).get('devices') == 1, f'a new password says what stays valid ({s} {str(r)[:100]})')
    s, _ = w('GET', '/api/me')
    s2, _ = other('GET', '/api/account')
    ok(s == 200 and s0 == 200 and s2 == 401, f'the one who changed it stays signed in, other sessions end ({s}, {s0} then {s2})')
    s, _ = a('POST', '/api/admin/users/update', {'id': ids()['mover'], 'password': 'mover-third-123456'})
    s, _ = w('GET', '/api/account')
    ok(s == 401, f'one set by an administrator ends them all ({s})')
    # a ticket of a half sign-in is no session, nor what a name with a colon makes of it
    for t in ('x:mover', ':', 'fido2:mover', 'a' * 5000):
        for p in ('totp', 'fido2'):
            s, b = client()('POST', f'/api/signin/{p}', {'ticket': t, 'code': '000000', 'id': 'x', 'client_data': 'x', 'authenticator_data': 'x', 'signature': 'x'})
            ok(s not in (0, 200, 500), f'/api/signin/{p} with the ticket {t[:12]!r}: {s}')


def part_floods():
    print('== floods')
    m = person('flood')
    pw = m('POST', '/api/account/dav-passwords', {'name': 'x'})[1]['password']
    t = time.time()
    s, b = dav('PROPPATCH', '/dav/~home/', 'flood', pw, b'<a>' + b'&' * 1000000 + b'</a>', {'content-type': 'application/xml'})
    ok(time.time() - t < 5, f'a megabyte of & is read at once ({time.time() - t:.1f} s, {s})')
    t = time.time()
    s, b = dav('PROPFIND', '/dav/~home/', 'flood', pw, b'<a>' + b''.join(b'<b xmlns:n%d="u">' % k for k in range(30000)) + b'</a>', {'content-type': 'application/xml'})
    ok(time.time() - t < 5, f'so are 30000 namespaces ({time.time() - t:.1f} s, {s})')
    for k in range(60):
        m('PUT', f'/api/raw/home/f{k}', b'')
    q = b'<propfind xmlns="DAV:"><prop>' + b''.join(b'<x%d%s xmlns="urn:x"/>' % (k, b'a' * 40) for k in range(12000)) + b'</prop></propfind>'
    s, b = dav('PROPFIND', '/dav/~home/', 'flood', pw, q, {'depth': '1', 'content-type': 'application/xml'})
    ok(len(b) < 10 << 20, f'a request of {len(q) >> 10} KiB is not answered with {len(b) >> 20} MiB ({s})')
    # a picture that says it is 65000 x 65000
    import zlib
    def chunk(k, d):
        return struct.pack('>I', len(d)) + k + d + struct.pack('>I', zlib.crc32(k + d))
    z = zlib.compressobj(9)
    side = 24000
    rows = b''.join(z.compress(b'\0' * (1 + side * 3)) for _ in range(side)) + z.flush()
    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', side, side, 8, 2, 0, 0, 0)) + chunk(b'IDAT', rows) + chunk(b'IEND', b'')
    m('PUT', '/api/raw/home/bomb.png', png)

    def rss():
        return int(re.search(r'VmHWM:\s+(\d+)', open(f'/proc/{node.pid}/status').read())[1]) >> 10
    before = rss()
    s, b, _ = m('GET', '/api/thumb/home/bomb.png', raw=True)
    if s == 404:
        s, b, _ = m('GET', '/api/pictures/thumb/home/bomb.png', raw=True)
    ok(rss() - before < 700, f'a picture of {len(png) >> 10} KiB does not take {rss() - before} MiB to look at ({s} {b[:60]!r})')
    # slow heads
    socks = []
    for _ in range(600):
        try:
            x = socket.create_connection(('127.0.0.1', P), timeout=3)
            x.sendall(b'GET / HTTP/1.1\r\nhost: x\r\nx: ')
            socks.append(x)
        except OSError:
            break
    s = ask(None, 'GET', '/signin')[0]
    t = time.time()
    ok(s == 200, f'with {len(socks)} connections that say nothing more, others are answered ({s})')
    closed = 0
    end = time.time() + 90
    while time.time() < end and closed == 0:
        time.sleep(3)
        for x in socks[:5]:
            x.setblocking(False)
            try:
                closed += x.recv(500) is not None
            except OSError:
                pass
    ok(closed > 0, f'and those are closed after a while ({time.time() - t:.0f} s)')
    for x in socks:
        x.close()
    # odd requests
    for what, d in (('two lengths', b'POST /api/signin HTTP/1.1\r\nhost: x\r\ncontent-length: 5\r\ncontent-length: 50\r\n\r\nhello'),
                    ('a length and chunks', b'POST /api/signin HTTP/1.1\r\nhost: x\r\ncontent-length: 5\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\nGET /api/me HTTP/1.1\r\nhost: x\r\n\r\n'),
                    ('a bare line feed in a name', b'GET / HTTP/1.1\r\nhost: x\r\nfoo\n: x\r\n\r\n')):
        r = raw_http(d, 3)
        ok(r.count(b'HTTP/1.1') <= 1 and b' 200 ' not in r.split(b'\r\n')[0], f'{what}: refused, one answer ({r[:40]!r})')
    for p in ('/api/cal/events', '/api/pim/events', '/api/calendar/events'):
        s, b = m('POST', p, {'title': 'x', 'start': '2026-12-0ř:10:00:00', 'at': '2026-1\u20ac-01T10:00:0'})
    ok(alive(), 'odd dates do not end anything')


def part_rooms():
    print('== editing together')
    w, r = person('writer'), person('reader')
    w('PUT', '/api/raw/home/plan.txt', b'the plan')
    s, sh = w('POST', '/api/shares', {'loc': 'home', 'path': 'plan.txt', 'user': 'reader', 'write': False})
    loc = f"s{sh['id']}"

    def opened(c, loc, path, view):
        s, e = c('POST', '/api/edit/open', {'loc': loc, 'path': path, 'view': view, 'app': 'word', 'editor': 'word', 'name': 'word'})
        return e.get('id') if s == 200 else info(f'edit/open: {s} {e}')
    er = opened(r, loc, '', True) or opened(r, loc, '', False)
    if not er:
        return
    join = lambda c, loc, path, e, k: c('POST', '/api/room/join', {'loc': loc, 'path': path, 'edit': e, 'app': 'word', 'shape': 1, 'key': k})
    s, jr = join(r, loc, '', er, 'kr')
    info(f'the reader joins: {s} {str(jr)[:160]}')
    s, x = r('POST', f"/api/room/{jr['room']}/seed?m={er}", b'FORGED BY THE READER')
    ew = opened(w, 'home', 'plan.txt', False)
    for _ in range(3):
        s, jw = join(w, 'home', 'plan.txt', ew, 'kw')
        if s != 409:
            break
    log = w('GET', f"/api/room/{jw['room']}/log?m={ew}", raw=True)[1] if s == 200 and jw.get('live') else b''
    ok(s == 200 and b'FORGED' not in log and jw.get('seed') is True, f'what a reader makes of the file is not what the writer gets ({s} live={jw.get("live")} seed={jw.get("seed")} {log[:40]!r})')
    s, x = w('POST', f"/api/room/{jw['room']}/seed?m={ew}", b'made by the writer')
    ok(s == 200, f'the writer makes it ({s} {str(x)[:80]})')
    s, jr = join(r, loc, '', er, 'kr')
    log = r('GET', f"/api/room/{jr['room']}/log?m={er}", raw=True)[1] if s == 200 else b''
    ok(jr.get('room') == jw['room'] and b'made by the writer' in log, f'and the reader comes into that room ({s})')
    s, _ = r('POST', f"/api/room/{jr['room']}/push?m={er}&n=1", b'reader writes')
    ok(s == 403, f'where they change nothing ({s})')


try:
    a = client()
    for _ in range(100):
        if a('POST', '/api/signin', {'name': USER, 'password': PW})[0] == 200:
            break
        time.sleep(0.2)
    a('GET', '/api/me')
    uid = a('GET', '/api/account')[1]['user']['id']
    a('PUT', '/api/raw/home/secret.txt', b'admin secret')
    plain = person('plain')
    for name in ('rights', 'sites', 'shares', 'links', 'rooms', 'routes', 'floods', 'signin'):
        if name in WANT:
            try:
                globals()['part_' + name]()
            except Exception as e:
                import traceback
                traceback.print_exc()
                ok(False, f'{name}: {type(e).__name__} {e}')
finally:
    node.terminate()
    try:
        node.wait(10)
    except subprocess.TimeoutExpired:
        node.kill()
    log = open(T + '/serve.log').read()
    ok('panicked' not in log, 'nothing panicked: ' + ' | '.join(re.findall(r'panicked at [^\n]*\n[^\n]*', log)[:5]))
    if fails:
        print(f'logs in {T}')
    else:
        shutil.rmtree(T, ignore_errors=True)
print(f'{fails} failed' if fails else 'all ok')
for n_ in notes:
    print(' - ' + n_)
sys.exit(1 if fails else 0)
