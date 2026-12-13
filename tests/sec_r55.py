"""Round 55: the first-year advisories of Nextcloud, ownCloud and OpenCloud tried on osada, on a
throwaway node of its own (port 18930). Every check says what an attacker would get; FAIL = osada
does what the advisory's product did. The crash tests come last (they may end the node).

    python3 -I tests/sec_r55.py target/release/osada"""
import base64, hashlib, hmac, http.cookiejar, json, os, shutil, struct, subprocess, sys, tempfile, time, urllib.request

BIN = sys.argv[1]
P = 18930
S = f'http://127.0.0.1:{P}'
USER, PW = 'x-admin', 'sec-admin-pass-12345'
fails = 0
notes = []


def ok(cond, what):
    global fails
    print(('ok   ' if cond else 'FAIL ') + what, flush=True)
    if not cond:
        fails += 1
        notes.append(what)


def info(what):
    print('info ' + what, flush=True)


def client(base=S):
    op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def call(method, path, body=None, raw=False, headers=None, shelf=True):
        data = body if isinstance(body, bytes) else (None if body is None else json.dumps(body).encode())
        h = {'content-type': 'application/octet-stream' if isinstance(body, bytes) else 'application/json'}
        if shelf:
            h['x-shelf'] = '1'
        h.update(headers or {})
        r = urllib.request.Request(base + path, method=method, data=data, headers=h)
        try:
            with op.open(r, timeout=60) as f:
                b = f.read()
                if raw:
                    return f.status, b, dict(f.headers)
                return f.status, (json.loads(b) if b.strip() else None)
        except urllib.error.HTTPError as e:
            b = e.read()
            return (e.code, b, dict(e.headers)) if raw else (e.code, b.decode(errors='replace'))
        except OSError as e:
            return (0, str(e).encode(), {}) if raw else (0, str(e))
    return call


def dav(method, path, user, pw, body=None, headers=None):
    h = {'authorization': 'Basic ' + base64.b64encode(f'{user}:{pw}'.encode()).decode()}
    h.update(headers or {})
    r = urllib.request.Request(S + path, method=method, data=body, headers=h)
    try:
        with urllib.request.urlopen(r, timeout=120) as f:
            return f.status, f.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()
    except OSError as e:
        return 0, str(e).encode()


def totp(secret_b32, t=None, step=0):
    key = base64.b32decode(secret_b32 + '=' * (-len(secret_b32) % 8), casefold=True)
    c = int((t or time.time()) // 30) + step
    d = hmac.new(key, struct.pack('>Q', c), hashlib.sha1).digest()
    o = d[-1] & 15
    return '%06d' % ((struct.unpack('>I', d[o:o + 4])[0] & 0x7fffffff) % 1000000)


def alive():
    return node.poll() is None and client()('GET', '/healthz', raw=True)[0] in (200, 404)


T = tempfile.mkdtemp(prefix='sec55-', dir='/var/tmp')
os.makedirs(T + '/data')
env = {'PATH': '/usr/bin:/bin', 'OSADA_DATA': T + '/data'}
subprocess.run([BIN, 'user', 'add', USER, '--admin'], input=PW + '\n', text=True, env=env, check=True, capture_output=True)
node = subprocess.Popen([BIN, 'serve'], env={**env, 'OSADA_BIND': f'127.0.0.1:{P}', 'OSADA_LINK_BIND': f'127.0.0.1:{P + 1}', 'OSADA_COOKIE': 'osada_s', 'OSADA_NODE': 'xs'},
                        stdout=open(T + '/serve.log', 'w'), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
try:
    a = client()
    for _ in range(100):
        if a('POST', '/api/signin', {'name': USER, 'password': PW})[0] == 200:
            break
        time.sleep(0.2)
    s, me = a('GET', '/api/account')
    uid = me['user']['id']
    a('POST', '/api/admin/groups', {'name': 'team', 'display': 'the team', 'ou': 1})
    s, gs = a('POST', '/api/admin/table/groups', {'limit': 50, 'params': {}})
    gid = next(r['id'] for r in gs['rows'] if r['name'] == 'team')
    people = {}
    for name in ('mate', 'outsider', 'third'):
        a('POST', '/api/admin/users', {'name': name, 'display': name, 'ou': 1, 'password': f'{name}-pass-123456'})
        c = client()
        c('POST', '/api/signin', {'name': name, 'password': f'{name}-pass-123456'})
        c('GET', '/api/me')
        people[name] = c
    s, us = a('POST', '/api/admin/table/users', {'limit': 50, 'params': {}})
    ids = {r['name']: r['id'] for r in us['rows']}
    for who in (uid, ids['mate']):
        a('POST', '/api/admin/groups/member', {'group': gid, 'user': who, 'member': True})
    out, third, mate = people['outsider'], people['third'], people['mate']
    g = f'g{gid}'
    a('POST', '/api/mkdir', {'loc': g, 'path': 'notes'})
    a('PUT', f'/api/raw/{g}/notes/hello.txt', b'hello group')
    a('POST', '/api/mkdir', {'loc': 'home', 'path': 'ro'})
    a('PUT', '/api/raw/home/ro/doc.txt', b'admin doc')
    a('PUT', '/api/raw/home/secret.txt', b'admin secret')
    a('POST', '/api/mkdir', {'loc': 'home', 'path': 'pubdir'})
    a('PUT', '/api/raw/home/pubdir/in.txt', b'in the link')

    print('== class 2: re-sharing what is shared with everyone (CVE-2017-0883)')
    s, e = a('POST', '/api/everyone', {'loc': g, 'path': 'notes', 'write': False})
    eloc = e['loc'] if s == 200 else None
    info(f'the group folder notes shared with everyone, read only: {s} {e}')
    s, _ = out('GET', f'/api/ls/{eloc}')
    info(f'outsider (not in the group) lists it: {s}')
    s, _ = out('PUT', f'/api/raw/{eloc}/x.txt', b'x')
    ok(s in (403, 400), f'outsider cannot write into the read-only everyone share ({s})')
    s, l = out('POST', '/api/links', {'loc': eloc, 'path': ''})
    ok(s != 200, f'outsider cannot make a PUBLIC link to a group item only shared inside ({s} {l})')
    if s == 200:
        s2, b, _ = client()('GET', f"/s/{l['token']}/raw/hello.txt", raw=True)
        info(f'  anyone reads through it: {s2} {b[:40]!r}')
    s, sh = out('POST', '/api/shares', {'loc': eloc, 'path': '', 'user': 'third', 'write': True})
    ok(s != 200, f'outsider cannot share the read-only item on to third WITH WRITE ({s} {sh})')
    if s == 200:
        s2, _ = third('PUT', f"/api/raw/s{sh['id']}/pwned.txt", b'written by third')
        s3, b, _ = a('GET', f'/api/raw/{g}/notes/pwned.txt', raw=True)
        info(f'  third writes into the group folder: {s2}; the group sees {s3} {b[:30]!r}')
    s, k = out('POST', '/api/keys', {'loc': eloc, 'path': '', 'name': 'k', 'write': True})
    ok(s != 200, f'outsider cannot make an API key on it ({s} {str(k)[:80]})')
    if s == 200:
        r = urllib.request.Request(S + '/api/v1/list', headers={'authorization': 'Bearer ' + k['key']})
        try:
            with urllib.request.urlopen(r, timeout=20) as f:
                info(f'  the key lists: {f.read()[:120]!r}')
        except urllib.error.HTTPError as x:
            info(f'  the key: {x.code}')
    s, e2 = a('POST', '/api/everyone', {'loc': 'home', 'path': 'ro', 'write': False})
    s, l2 = out('POST', '/api/links', {'loc': e2['loc'], 'path': ''})
    ok(s != 200, f'outsider cannot link admin\'s everyone-shared home folder ({s})')
    if s == 200:
        s2, b, _ = client()('GET', f"/s/{l2['token']}/raw/doc.txt", raw=True)
        info(f'  through it: {s2} {b[:30]!r} (the caller\'s own home at that path, or admin\'s?)')

    # the owner's answer: anyone on the group folder's level shares on, even outside; that is where it ends
    s, ml = mate('POST', '/api/links', {'loc': g, 'path': 'notes'})
    ok(s == 200, f'a group member makes a public link to a group item ({s} {str(ml)[:80]})')
    s, ms = mate('POST', '/api/shares', {'loc': g, 'path': 'notes', 'user': 'third', 'write': True})
    ok(s == 200, f'a group member shares a group item with someone outside ({s} {str(ms)[:80]})')
    if s == 200:
        s2, _ = third('POST', '/api/shares', {'loc': f"s{ms['id']}", 'path': '', 'user': 'outsider', 'write': True})
        ok(s2 != 200, f'its recipient cannot share it on ({s2})')
        s2, _ = third('POST', '/api/links', {'loc': f"s{ms['id']}", 'path': ''})
        ok(s2 != 200, f'its recipient cannot link it ({s2})')
        s2, _ = third('POST', '/api/keys', {'loc': f"s{ms['id']}", 'path': '', 'name': 'k'})
        ok(s2 != 200, f'its recipient cannot make an API key on it ({s2})')
    s, k = mate('POST', '/api/keys', {'loc': g, 'path': 'notes', 'name': 'k', 'write': True})
    ok(s != 200, f'no API key on a group folder (it would open the same path in the home) ({s} {str(k)[:80]})')

    print('== class 1: writing into a read-only share (CVE-2016-9461, 2017-0884, 2016-9462)')
    s, sh = a('POST', '/api/shares', {'loc': 'home', 'path': 'ro', 'user': 'third', 'write': False})
    sl = f"s{sh['id']}"
    s, _ = third('PUT', f'/api/raw/{sl}/new.txt', b'x')
    ok(s == 403, f'raw PUT into it refused ({s})')
    s, _ = third('PUT', f'/api/raw/{sl}/doc.txt', b'x')
    ok(s == 403, f'raw PUT over a file in it refused ({s})')
    s, _ = third('POST', '/api/mkdir', {'loc': sl, 'path': 'd'})
    ok(s == 403, f'mkdir in it refused ({s})')
    s, _ = third('POST', '/api/mv', {'loc': sl, 'from': 'doc.txt', 'to': 'moved.txt'})
    ok(s in (403, 400, 422), f'mv in it refused ({s})')
    s, _ = third('POST', '/api/rm', {'loc': sl, 'paths': ['doc.txt']})
    ok(s in (403, 400, 422), f'rm in it refused ({s})')
    s, _ = third('PUT', f'/api/rendition/{sl}/doc.txt?kind=pdf', b'%PDF-1.4 x')
    ok(s in (403, 400, 404), f'rendition PUT on it refused ({s})')
    s, _ = third('POST', '/api/restore', {'loc': sl, 'path': 'doc.txt', 'snap': 'x'})
    ok(s in (403, 400, 404, 422), f'restore of a version in it refused ({s})')
    s, dp = third('POST', '/api/account/dav-passwords', {'name': 'sec'})
    tpw = dp['password']
    base = f'/dav/~{sl}'
    for m, path, body, hdr in [
        ('PUT', '/new.txt', b'x', {}),
        ('MKCOL', '/newdir', None, {}),
        ('DELETE', '/doc.txt', None, {}),
        ('MOVE', '/doc.txt', None, {'destination': f'{S}/dav/~home/stolen.txt'}),
        ('PROPPATCH', '/doc.txt', b'<?xml version="1.0"?><D:propertyupdate xmlns:D="DAV:"><D:set><D:prop><D:getlastmodified>Thu, 01 Jan 1970 00:00:00 GMT</D:getlastmodified></D:prop></D:set></D:propertyupdate>', {}),
        ('LOCK', '/locked-new.txt', b'<?xml version="1.0"?><D:lockinfo xmlns:D="DAV:"><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype></D:lockinfo>', {}),
    ]:
        s, b = dav(m, base + path, 'third', tpw, body, hdr)
        ok(s == 403, f'DAV {m} {path} in the read-only share refused ({s})')
    dav('PUT', '/dav/~home/mine.txt', 'third', tpw, b'third own')
    s, b = dav('COPY', '/dav/~home/mine.txt', 'third', tpw, None, {'destination': f'{S}{base}/copied.txt'})
    ok(s == 403, f'DAV COPY from own home INTO the read-only share refused ({s})')
    s, b = dav('COPY', base + '/doc.txt', 'third', tpw, None, {'destination': f'{S}/dav/~home/copy.txt'})
    ok(s in (201, 204), f'DAV COPY out of it into own home works ({s})')
    s, b = dav('PROPFIND', '/dav/~s999999/', 'third', tpw, None, {'depth': '1'})
    ok(s == 404, f'DAV someone else\'s share id: not found ({s})')
    s, b = dav('PROPFIND', f'/dav/~g{gid}/', 'third', tpw, None, {'depth': '1'})
    ok(s == 404, f'DAV a group folder third is not in: not found ({s})')
    s, b = dav('PROPFIND', '/dav/~m1/', 'third', tpw, None, {'depth': '1'})
    ok(s in (404, 400), f'DAV a mount id not theirs: not found ({s})')

    print('== class 5: out of a public link (CVE-2026-23989, GHSA-vf5j)')
    s, pl = a('POST', '/api/links', {'loc': 'home', 'path': 'pubdir'})
    tok = pl['token']
    an = client()
    s, b, _ = an('GET', f'/s/{tok}/raw/in.txt', raw=True)
    ok(s == 200 and b == b'in the link', f'the link serves its file ({s})')
    for p in ['/raw/..%2fsecret.txt', '/raw/%2e%2e/secret.txt', '/raw/..%2F..%2Fro%2Fdoc.txt', '/ls/..', '/ls/%2e%2e', '/raw/%2e%2e%2fsecret.txt', '/md/..%2fsecret.txt', '/raw/in.txt%00/../../secret.txt']:
        s, b, _ = an('GET', f'/s/{tok}{p}', raw=True)
        ok(b'admin secret' not in b and b'admin doc' not in b, f'link path {p}: nothing outside ({s})')
    s, fl = a('POST', '/api/links', {'loc': 'home', 'path': 'pubdir/in.txt'})
    s, b, _ = an('GET', f"/s/{fl['token']}/raw/..%2f..%2fsecret.txt", raw=True)
    ok(b'admin secret' not in b, f'a file link with a path after it serves only its file ({s} {b[:20]!r})')
    s, b, _ = an('GET', '/s/' + tok[:-2] + 'zz/raw/in.txt', raw=True)
    ok(s == 404, f'a wrong token: not found ({s})')

    print('== class 19/9: admin areas, other people\'s attributes (CVE-2012-4752, GHSA-wrv2)')
    for m, p, body in [('GET', '/api/users', None), ('POST', '/api/users', {'username': 'evil', 'password': 'evil-pass-1234', 'admin': True}),
                       ('GET', '/api/oidc/clients', None), ('POST', '/api/oidc/clients', {'name': 'x', 'redirect_uris': ['https://x/cb']}),
                       ('GET', '/api/federation', None), ('POST', '/api/federation/settings', {'open': True}), ('GET', '/api/backup', None),
                       ('PUT', '/api/backup', {}), ('GET', '/api/files/stores', None), 
                       ('POST', '/api/admin/users', {'name': 'evil', 'display': 'e', 'ou': 1, 'password': 'evil-pass-123456'}),
                       ('POST', '/api/admin/grants', {'scope': 1, 'role': 'admin', 'subject': {'kind': 'user', 'id': 'x'}}), ('POST', '/api/admin/logs/ql', {'q': 'dataset = signins', 'from': 0, 'to': 1}),
                       ('GET', '/api/mail/users', None), ('POST', '/api/admin/modules/keys', {'id': 'app:x', 'name': 'k'}), ('POST', '/api/admin/table/users', {'limit': 5, 'params': {}})]:
        s, b = out(m, p, body)
        ok(s in (401, 403, 404, 405), f'a plain user: {m} {p} refused ({s} {str(b)[:60]})')
    for p in ('/api/people', '/api/usernames', '/api/everyone'):
        s, b = out('GET', p)
        info(f'a plain user sees {p}: {s} {json.dumps(b)[:300] if s == 200 else b}')
        txt = json.dumps(b) if s == 200 else ''
        ok(not any(k in txt for k in ('"admin": true', 'pw_hash', 'remote_cidrs', 'totp', '"is_admin"')), f'{p} shows no rights or secrets of others')

    print('== class 15: forged requests (CVE-2012-2397, 4391, 4393)')
    s, _ = third('POST', '/api/mkdir', {'loc': 'home', 'path': 'csrf'}, shelf=False)
    ok(s == 403, f'a state change without X-Shelf refused ({s})')
    s, _ = a('POST', '/api/admin/users', {'name': 'csrfuser', 'display': 'c', 'ou': 1, 'password': 'csrf-pass-123456'}, shelf=False)
    ok(s == 403, f'an admin change without X-Shelf refused ({s})')
    s, _ = a('POST', '/api/module/v1/users', {'name': 'modcsrf', 'display': 'c', 'ou': 1, 'password': 'modcsrf-pass-1234'}, shelf=False)
    ok(s in (401, 403), f'the module API takes no session cookie ({s})')
    s, _ = a('POST', '/api/edit/close', {'loc': 'home', 'path': 'secret.txt'}, shelf=False)
    info(f'/api/edit/close without X-Shelf (a beacon): {s}')
    s, b, h = client()('GET', '/signin?next=//evil.example/x', raw=True)
    info(f'/signin?next=//evil.example: {s} location={h.get("Location") or h.get("location")}')

    print('== class 16: guessing a second factor (CVE-2012-4392, brute force)')
    s, t = out('POST', '/api/account/totp/begin')
    secret = t.get('secret') if s == 200 else None
    s, _ = out('POST', '/api/account/totp/confirm', {'code': totp(secret)})
    info(f'outsider turned on TOTP: {s}')
    wrong, limited, rounds = 0, 0, 12
    t0 = time.time()
    for i in range(rounds):
        c = client()
        s, st = c('POST', '/api/signin', {'name': 'outsider', 'password': 'outsider-pass-123456'})
        if s != 200 or not isinstance(st, dict) or 'ticket' not in st:
            limited += 1
            info(f'  round {i}: sign-in {s} {str(st)[:80]}')
            break
        good = {totp(secret, step=k) for k in (-1, 0, 1)}
        for j in range(5):
            code = next(f'{n:06d}' for n in range(i * 7 + j * 131, 1000000) if f'{n:06d}' not in good)
            s, b = c('POST', '/api/signin/totp', {'ticket': st['ticket'], 'code': code})
            if s == 429 or 'wait for the next code' in str(b):
                limited += 1
            elif s != 200:
                wrong += 1
    steps = int(time.time() // 30) - int(t0 // 30) + 1
    info(f'{wrong} wrong TOTP codes tried in {rounds} sign-ins over {steps} step(s), {limited} refused unchecked')
    ok(limited > 0 and wrong <= 3 * steps, f'at most 3 wrong TOTP codes per 30-s step, across sign-ins ({wrong} wrong, {limited} refused)')
    c = client()
    s, st = c('POST', '/api/signin', {'name': 'outsider', 'password': 'outsider-pass-123456'})
    s2, b2 = c('POST', '/api/signin/totp', {'ticket': st.get('ticket', '') if isinstance(st, dict) else '', 'code': totp(secret)}) if s == 200 else (s, None)
    info(f'the right code in the same step: {s2} {str(b2)[:80]}')
    time.sleep(31 - time.time() % 30)
    c = client()
    s, st = c('POST', '/api/signin', {'name': 'outsider', 'password': 'outsider-pass-123456'})
    s2, b2 = c('POST', '/api/signin/totp', {'ticket': st.get('ticket', '') if isinstance(st, dict) else '', 'code': totp(secret)}) if s == 200 else (s, None)
    ok(s2 == 200, f'the next step\'s right code signs in ({s2} {str(b2)[:80]})')

    print('== class 10: filling the disk through a group folder (CVE-2017-0887)')
    s, ov = a('GET', '/api/admin/overview')
    pl = ov['placement']
    root = next(k for k, o in pl['ous'].items() if o['parent'] is None)
    pl['ous'][root]['storage_limit'] = 1 << 20
    s, r = a('POST', '/api/admin/placement', pl)
    info(f'the root OU: 1 MiB for accounts and group folders ({s})')
    s, _ = mate('PUT', f'/api/raw/{g}/big.bin', b'x' * (900 << 10))
    ok(s == 200, f'900 KiB into the group folder fit ({s})')
    s, _ = mate('PUT', f'/api/raw/{g}/big2.bin', b'x' * (300 << 10))
    ok(s == 507, f'300 KiB more do not: the group folder has its own limit ({s})')
    s, _ = a('PUT', f'/api/raw/{g}/big3.bin', b'x' * (300 << 10))
    ok(s == 507, f'nor from another member ({s})')
    s, _ = mate('PUT', '/api/raw/home/mine.bin', b'x' * (300 << 10))
    ok(s == 200, f'the member\'s own home is apart ({s})')
    s, sp = mate('GET', f'/api/space/{g}')
    info(f'the group folder\'s room: {s} {sp}')
    s, _ = mate('PUT', f'/api/raw/{g}/big.bin', b'y' * (800 << 10))
    ok(s == 200, f'replacing a file with a smaller one goes through ({s})')
    pl['ous'][root]['storage_limit'] = None
    s, r = a('POST', '/api/admin/placement', pl)

    print('== class 17: crashes (CVE-2017-0886 recursion, GHSA-p6cc search crash)')
    n = 140000
    deep = ('<?xml version="1.0"?><D:propfind xmlns:D="DAV:">' + '<a>' * n + '</a>' * n + '</D:propfind>').encode()
    info(f'a PROPFIND of {len(deep)} bytes, {n} elements deep')
    s, b = dav('PROPFIND', '/dav/~home/', 'third', tpw, deep, {'depth': '0', 'content-type': 'application/xml'})
    time.sleep(1)
    ok(alive(), f'the node is alive after a deeply nested DAV body ({s})')
    if alive():
        for q, n in [('(' * 200 + '1' + ')' * 200, 200), ('abs(' * 200 + '1' + ')' * 200, 200), (' or '.join(['true'] * 900), 0)]:
            s, b = a('POST', '/api/admin/logs/ql', {'q': 'dataset = auth | filter ' + q + ' = 1', 'from': 0, 'to': int(time.time() * 1000)})
            ok(s == 200, f'a log query {q[:6]!r}… {n} deep, {len(q)} long still runs ({s} {str(b)[:100]})')
        for q in ['(' * 1500 + '1' + ')' * 1500, 'abs(' * 1300 + '1' + ')' * 1300, '(' * 60000 + '1' + ')' * 60000, '- ' * 100000 + '1']:
            s, b = a('POST', '/api/admin/logs/ql', {'q': 'dataset = signins | filter ' + q + ' = 1', 'from': 0, 'to': int(time.time() * 1000)})
            time.sleep(1)
            ok(alive(), f'the node is alive after a log query {q[:6]!r}… {len(q)} long ({s} {str(b)[:100]})')
            if not alive():
                break
finally:
    node.terminate()
    try:
        node.wait(10)
    except subprocess.TimeoutExpired:
        node.kill()
    rc = node.returncode
    tail = open(T + '/serve.log').read()[-1500:]
    if rc not in (0, -15, None):
        print(f'the node ended with {rc}; its log ends:\n{tail}')
    if fails:
        print(f'logs in {T}')
    else:
        shutil.rmtree(T, ignore_errors=True)
print(f'{fails} failed' if fails else 'all ok')
for n_ in notes:
    print(' - ' + n_)
sys.exit(1 if fails else 0)
