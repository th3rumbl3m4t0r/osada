"""Round 66: every route of the API with rubbish in every field, by a plain user and by the
administrator, on a throwaway node (port 18930, data in /var/tmp). The fields are learned from what
the node says is missing; then one after another holds what no field should.

    python3 -I tests/fuzz_api.py target/release/osada [seconds, 900 by default] [part of a path]

FAIL = a 500, a closed connection, an answer after more than 8 s, a panic, a node that grows by
more than 1 GiB or that no longer answers."""
import os, random, sys
HERE = os.path.dirname(os.path.realpath(__file__))
LIMIT = float(sys.argv[2]) if len(sys.argv) > 2 else 900
ONLY = sys.argv[3] if len(sys.argv) > 3 else ''
sys.argv = sys.argv[:2]
exec(open(HERE + '/sec_r66.py').read().split('\ndef part_routes')[0].split('"""', 2)[2].replace("sec66-", "fuzz-"))
random.seed(int(os.environ.get('SEED', '66')))

DEEP = {}
for _ in range(100):
    DEEP = {'a': DEEP}
BAD = ['', ' ', '.', '..', '/', '../../../etc/passwd', 'a/../../b', '/etc/passwd', '\0', 'a\0b', '\u202e\u0301x', '\u20ac' * 90, 'ß', 'x' * 100000,
       "'; DROP TABLE users; --", '%00%2e%2e%2f', '%', '*', '\\', '\r\nX-Evil: 1', '<script>alert(1)</script>', '{{7*7}}', '$(id)', '`id`', '-rf', '--help',
       '2026-02-30', '2026-1\u20ac-01', '99999999-99-99T99:99:99', '-1', '1e999', '1\u20acm', '99999999999999999999d', '0s', '(((((((((', '(a+)+$', 'file:///etc/passwd',
       'http://127.0.0.1:18930/api/me', 'http://[::1', 'https://\u20ac/', '0.0.0.0/0', '::/999', 'xs',
       0, 1, -1, 2**31, 2**53, 2**63 - 1, 2**63, -2**63, 2**64 - 1, 1e308, -0.5, True, None, [], [None], [[]], ['x'] * 3000, [1, 2], {}, {'': ''}, {'kind': 'x'}, DEEP]
PATHS = ['..', '%2e%2e', '%00', '%ff', '%E2%82%AC', "'", '%25', 'x' * 3000, '-1', '99999999999999999999', '..%2f..%2fetc%2fpasswd', '%0d%0aX:%201', 'xs', '1']
SKIP = re.compile(r'^/api/(signout|logout|account/end-session|account/password|password|signin)')


class Who:
    def __init__(self, name, pw):
        self.name, self.pw, self.k = name, pw, None
        self.sign_in()

    def sign_in(self):
        s, r, h = client()('POST', '/api/signin', {'name': self.name, 'password': self.pw}, raw=True)
        c = [v for k, v in h.items() if k.lower() == 'set-cookie']
        assert s == 200 and c, f'{self.name} cannot sign in: {s} {r[:200]!r}'
        self.cookie = c[0].split(';')[0]

    def ask(self, method, path, body=None, raw=None):
        h = {'x-shelf': '1', 'cookie': self.cookie, 'content-type': 'application/json'}
        d = raw if raw is not None else None if body is None else json.dumps(body).encode()
        for again in (True, False):
            if self.k is None:
                self.k = http.client.HTTPConnection('127.0.0.1', P, timeout=10)
            try:
                self.k.request(method, path, d, h)
                r = self.k.getresponse()
                if 'event-stream' in (r.headers.get('content-type') or ''):
                    self.k.close()
                    self.k = None
                    return r.status, b'(streams)'
                b = r.read(20000)
                if not r.isclosed():
                    self.k.close()
                    self.k = None
                return r.status, b
            except TimeoutError:
                self.k = None
                return -1, b'no answer in 10 s'
            except (OSError, http.client.HTTPException) as e:
                self.k = None
                if not again:       # (the first may have been a connection the node had closed)
                    return 0, repr(e).encode()


def rss():
    return int(re.search(r'VmRSS:\s+(\d+)', open(f'/proc/{node.pid}/status').read())[1]) >> 10


def guess(msg, name):
    """A value of the type the node says it wants."""
    if 'expected a sequence' in msg:
        return []
    if re.search(r'expected (a map|struct|internally|adjacently)', msg):
        return {}
    if re.search(r'expected (u|i|usize|isize)\d*|integer', msg):
        return 1
    if re.search(r'expected f\d\d|floating', msg):
        return 1.0
    if 'expected a boolean' in msg:
        return False
    m = re.search(r'unknown variant `[^`]*`, expected (?:one of )?`([^`]+)`', msg)
    if m:
        return m[1]
    return 'x'


def shape(w, method, path):
    """The body a call wants, found out field by field."""
    b = {}
    for _ in range(30):
        s, r = w.ask(method, path, b)
        t = r.decode(errors='replace')
        if s not in (400, 415, 422):
            break
        m = re.search(r'missing field `([^`]+)`', t)
        if m and m[1] not in b:
            b[m[1]] = {'path': 'a.txt', 'loc': 'home'}.get(m[1], 'x')
            continue
        m = re.search(r'JSON body into the target type: ([a-zA-Z_]+)[^:]*: (.*)', t)
        if m and m[1] in b:
            v = guess(m[2], m[1])
            if v != b[m[1]]:
                b[m[1]] = v
                continue
        break
    return b


a = client()
for _ in range(100):
    if a('POST', '/api/signin', {'name': USER, 'password': PW})[0] == 200:
        break
    time.sleep(0.2)
a('GET', '/api/me')
person('plain')
bad, slow, stalled, waits, calls = {}, {}, {}, {}, 0
t0 = time.time()
try:
    rs = sorted((p, m) for p, ms in routes().items() for m in ms if m in ('get', 'post', 'put', 'delete', 'patch') and not SKIP.match(p) and ONLY in p)
    before = top = rss()
    for w in (Who('plain', 'plain-pass-123456'), Who(USER, PW)):
        half = time.time() + (LIMIT - (time.time() - t0)) / (2 if w.name == 'plain' else 1)
        work = []
        shapes = {}
        for p, m in rs:
            for v in PATHS if '{' in p else ():
                work.append((p, m, re.sub(r'\{[^}]+\}', lambda _: v, p), None if m == 'get' else {}, None))
            if m == 'get':
                fields = ('path', 'loc', 'id', 'q', 'from', 'to', 'limit', 'offset', 'name', 'site', 'user', 'ou', 'since', 'at', 'n', 'm', 'v', 'size', 'token', 'node')
                for f in fields:
                    for v in random.sample(BAD, 12):
                        v = v if isinstance(v, str) else json.dumps(v)
                        base = {'path': 'a.txt', 'loc': 'home', 'id': '1', 'q': 'x', f: v[:20000]}
                        work.append((p, m, fill(p) + '?' + urllib.parse.urlencode(base), None, None))
            else:
                sh = shapes[p, m] = shape(w, m.upper(), fill(p))
                for f in sh:
                    for v in BAD:
                        work.append((p, m, fill(p), {**sh, f: v}, None))
                for v in BAD:
                    work.append((p, m, fill(p), v, None))
                for d in (b'', b'{', b'[' * 100000, b'{"a":' * 50000, b'\xff\xfe', b'{"x":1,"x":2}', os.urandom(3000), b'BEGIN:VCALENDAR\r\n' * 3000):
                    work.append((p, m, fill(p), None, d))
        random.shuffle(work)
        info(f'{w.name}: {len(work)} calls to make; fields known of {sum(1 for x in shapes.values() if x)} of {len(shapes)} calls that take a body')
        n401, last = 0, []
        seen = {}
        for i, (p, m, url, body, raw) in enumerate(work):
            if time.time() > half:
                info(f'(time is up after {i} of them)')
                break
            if stalled.get((m, p), 0) > 2:
                continue
            t = time.time()
            s, b = w.ask(m.upper(), url, body, raw)
            took = time.time() - t
            calls += 1
            if s == 429:
                waits[m, p] = waits.get((m, p), 0) + 1
            seen[s] = seen.get(s, 0) + 1
            what = f'{w.name} {m.upper()} {url[:90]} {json.dumps(body)[:160] if raw is None else raw[:30]}'
            if s in (0, 500) and len(bad.setdefault((m, p, b[:60]), [])) < 3:
                bad[m, p, b[:60]].append(f'{s} {b[:160]!r} <- {what}')
            if took > 8 or s == -1:
                stalled[m, p] = stalled.get((m, p), 0) + 1
                slow.setdefault((m, p), f'{took:.0f} s: {what}')
            if s == 401 and '/oidc/' not in p:
                n401 += 1
                if n401 % 50 == 1 and w.ask('GET', '/api/me')[0] == 401:
                    info(f'{w.name}: the session is gone after {last}')
                    w.sign_in()
            last = (last + [what[:200]])[-6:]
            if i % 200 == 0:
                top = max(top, rss())
                if node.poll() is not None:
                    bad['end', '', b''] = [f'the node ended: {node.returncode}, at about {what}']
                    break
        info(f'{w.name}: answers {dict(sorted(seen.items()))}')
    print(f'{calls} calls in {time.time() - t0:.0f} s; memory {before} MiB before, {top} at most, {rss() if node.poll() is None else 0} after')
    info(f'429 from {waits}')
    for v in list(bad.values())[:40]:
        for x in v:
            print('   500 ' + x)
    for v in slow.values():
        print('   slow ' + v)
    ok(not bad, f'no call ends in a 500 or a closed connection ({len(bad)} kinds)')
    ok(not slow, f'none takes more than 8 s ({len(slow)})')
    ok(top - before < 1024, f'the node grew by {top - before} MiB at most')
    ok(alive(), 'the node answers')
    s, r = client()('POST', '/api/signin', {'name': USER, 'password': PW})
    ok(s == 200 or s == 429, f'and the administrator signs in, or waits for the wrong passwords just tried in their name ({s} {str(r)[:120]})')
    s, r = client()('POST', '/api/signin', {'name': 'plain', 'password': 'plain-pass-123456'})
    ok(s in (200, 429), f'the plain user too ({s} {str(r)[:120]})')
finally:
    node.terminate()
    try:
        node.wait(10)
    except subprocess.TimeoutExpired:
        node.kill()
    log = open(T + '/serve.log', errors='replace').read()
    pan = sorted(set(re.findall(r'panicked at [^\n]*\n[^\n]*', log)))
    ok(not pan, 'nothing panicked: ' + ' | '.join(pan[:20]))
    outside = [p for p in ('/etc/passwd.x', '/x', '/a.txt', '/b') if os.path.exists(p)]
    ok(not outside, f'nothing was written outside ({outside})')
    if fails:
        print(f'logs in {T}')
    else:
        shutil.rmtree(T, ignore_errors=True)
print(f'{fails} failed' if fails else 'all ok')
sys.exit(1 if fails else 0)
