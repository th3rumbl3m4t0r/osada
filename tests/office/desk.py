"""The office in windows of its own: osada's desktop program opens a document in WordCraft,
GridCraft or DeckCraft, on a software-drawn screen, against a real osada, with somebody else in it in
a browser. OSADA_DESKTOP: the program; OSADA_APPS: a folder with the three apps."""
import os
import socket
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from kit import *  # noqa: E402,F403
from web import KINDS  # noqa: E402

DESKTOP = os.environ.get('OSADA_DESKTOP', '/c/out/osada-desktop')
APPS = os.environ.get('OSADA_APPS', '/c/out/quick/1')
APP = {'docx': 'wordcraft', 'xlsx': 'gridcraft', 'pptx': 'deckcraft'}
TOKEN = 'ab' * 32


class Lines:
    """JSON lines over a socket, one answer each."""

    def __init__(self, s):
        self.s, self.b = s, b''

    def ask(self, v, secs=60):
        self.s.settimeout(secs)
        self.s.sendall((json.dumps(v) + '\n').encode())
        while b'\n' not in self.b:
            c = self.s.recv(1 << 20)
            if not c:
                raise RuntimeError('it hung up')
            self.b += c
        line, self.b = self.b.split(b'\n', 1)
        return json.loads(line)


def screen(n=':77'):
    if not os.path.exists('/tmp/.X11-unix/X' + n[1:]):
        subprocess.Popen(['Xvfb', n, '-screen', '0', '1500x950x24'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        assert until(lambda: os.path.exists('/tmp/.X11-unix/X' + n[1:]))
        subprocess.Popen(['openbox'], env={**os.environ, 'DISPLAY': n}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return n


class Desk:
    """One person's computer: osada desktop signed in, the apps installed for `pin`."""

    def __init__(self, osada, who, pin=None):
        self.osada, self.who = osada, who
        self.dir = tempfile.mkdtemp(prefix=f'osada-desk-{who}-', dir='/var/tmp')
        s, v = getattr(osada, who)('POST', '/api/account/dav-passwords', {'name': 'this computer'})
        assert s == 200, v
        conf = self.dir + '/conf/osada-desktop'
        os.makedirs(conf); os.makedirs(self.dir + '/run', 0o700); os.makedirs(self.dir + '/ports')
        self.conf = conf
        json.dump({'server': osada.base, 'user': who, 'pw_in_file': True, 'browser': self.dir + '/browser'}, open(conf + '/settings.json', 'w'))
        open(conf + '/password', 'w').write(v['password'])
        open(self.dir + '/browser', 'w').write(f'#!/bin/sh\necho "$@" >> {self.dir}/browser.log\n')
        os.chmod(self.dir + '/browser', 0o755)
        self.install(pin or osada.anna('GET', '/api/craft')[1]['pin'])
        self.proc = None
        self.start()

    def install(self, pin):
        shutil.rmtree(self.dir + '/apps', ignore_errors=True)
        os.makedirs(f'{self.dir}/apps/{pin}')
        for a in APP.values():
            token = '' if a == 'deckcraft' else f'--control-token {TOKEN}'
            # (each start listens for the tests, at a port of its own)
            p = f'{self.dir}/apps/{pin}/{a}'
            open(p, 'w').write(f'#!/bin/bash\np=$((20000 + $$ % 40000))\necho "$$ $p" > {self.dir}/ports/$$\nexec {APPS}/{a} --control $p {token} "$@" >> {self.dir}/{a}.log 2>&1\n')
            os.chmod(p, 0o755)

    def start(self):
        env = {'PATH': '/usr/bin:/bin', 'HOME': self.dir, 'XDG_CONFIG_HOME': self.dir + '/conf', 'XDG_DATA_HOME': self.dir + '/data', 'XDG_RUNTIME_DIR': self.dir + '/run', 'DISPLAY': screen(),
               'GDK_BACKEND': 'x11', 'GSK_RENDERER': 'cairo', 'OSADA_DESKTOP_DEBUG': self.dir + '/dbg.sock', 'OSADA_CRAFT_APPS': self.dir + '/apps', 'LIBGL_ALWAYS_SOFTWARE': '1', 'LANG': 'C.UTF-8'}
        if os.path.exists(self.dir + '/dbg.sock'):
            os.remove(self.dir + '/dbg.sock')
        self.proc = subprocess.Popen(['dbus-run-session', '--', DESKTOP], env=env, stdout=open(self.dir + '/desktop.log', 'a'), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True)
        if not until(lambda: self.ask({'state': True})['paired'], 30):
            raise RuntimeError('osada desktop did not start: ' + self.log())

    def ask(self, v, secs=90):
        s = socket.socket(socket.AF_UNIX)
        s.settimeout(secs)
        s.connect(self.dir + '/dbg.sock')
        try:
            return Lines(s).ask(v, secs)
        finally:
            s.close()

    def log(self, n=2500):
        return ''.join(open(self.dir + '/' + f, errors='replace').read()[-n:] for f in sorted(os.listdir(self.dir)) if f.endswith('.log') and f != 'browser.log')

    def office(self, name):
        return next((x for x in self.ask({'state': True})['office'] if x['name'] == name), None)

    def notes(self):
        return self.ask({'state': True})['notes']

    def browsed(self):
        return open(self.dir + '/browser.log').read().split() if os.path.exists(self.dir + '/browser.log') else []

    def open(self, loc, path, ro=False, how='office', wait=True, name=None):
        had = set(os.listdir(self.dir + '/ports'))
        self.ask({'open': {'loc': loc, 'path': path, 'ro': ro, 'how': how, **({'name': name} if name else {})}})
        if not wait:
            return None
        got = until(lambda: set(os.listdir(self.dir + '/ports')) - had and open(self.dir + '/ports/' + (set(os.listdir(self.dir + '/ports')) - had).pop()).read().split(), 20)
        if not got:
            raise RuntimeError(f'{path}: no app was started: {self.notes()} {self.log()}')
        a = App(self, name or path.rsplit('/', 1)[-1], int(got[0]), int(got[1]))
        if not until(lambda: a.said().get('phase') in ('live', 'offline', 'looking'), 90):
            raise RuntimeError(f'{path} did not open: {self.office(a.name)} {self.log()}')
        return a

    def quit(self, how='ask'):
        if how == 'kill':
            pid = subprocess.run(['pgrep', '-f', '-g', str(self.proc.pid), '^' + DESKTOP], capture_output=True, text=True).stdout.split()
            [os.kill(int(p), 9) for p in pid]
        else:
            try:
                self.ask({'quit': True})
            except (OSError, RuntimeError):
                pass
        self.proc.wait(60)

    def close(self):
        if self.proc.poll() is None:
            self.quit()
        subprocess.run(['pkill', '-f', self.dir], capture_output=True)
        shutil.copy(self.dir + '/desktop.log', f'{OUT}/desktop-{self.who}.log')
        shutil.rmtree(self.dir, ignore_errors=True)


class App:
    """A window with a document in it."""

    def __init__(self, desk, name, pid, port):
        self.desk, self.name, self.pid, self.port, self.at, self.word = desk, name, pid, port, None, ''
        def up():
            self.l = Lines(socket.create_connection(('127.0.0.1', port), 5))
            return True
        assert until(up, 90), f'{name}: its app does not listen: {desk.log()}'
        self.n = 0
        if 'deckcraft' not in open(f'/proc/{pid}/cmdline').read():
            r = self.ask('auth', {'token': TOKEN})
            assert r.get('ok'), r

    def ask(self, method, params=None):
        self.n += 1
        return self.l.ask({'id': self.n, 'method': method, 'params': params or {}})

    def run(self, id, /, **params):
        r = self.ask('engine.execute', {'command': id, 'params': params})
        if not r.get('ok'):
            raise RuntimeError(f'{id}: {r.get("error")}')
        return r.get('result')

    def said(self):
        return (self.desk.office(self.name) or {}).get('said') or {}

    def quiet(self, secs=30):
        return until(lambda: (lambda s: s.get('phase') == 'live' and not s['unsaved'] and not s['saving'])(self.said()), secs)

    def alive(self):
        try:
            return open(f'/proc/{self.pid}/stat').read().rsplit(') ', 1)[1][0] != 'Z'
        except OSError:
            return False

    def shot(self, name):
        p = f'{OUT}/{name}.png'
        r = self.ask('ui.screenshot', {'path': p})
        return r.get('ok')

    def leave(self):
        """Its window closed, as with the window's button."""
        w = subprocess.run(['xdotool', 'search', '--pid', str(self.pid)], capture_output=True, text=True, env={**os.environ, 'DISPLAY': screen()}).stdout.split()
        for x in w:
            subprocess.run(['xdotool', 'windowclose' if len(w) < 1 else 'windowquit', x], capture_output=True, env={**os.environ, 'DISPLAY': screen()})
        return until(lambda: not self.alive(), 40)


def both(o, ok, k):
    """Anna in the app, Bob in a browser: the same document."""
    name, get = f'n.{k.ext}', lambda: k.read(o.anna.get('home', f'n.{k.ext}'))
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'bob')['bob']
    d = Desk(o, 'anna')
    a = d.open('home', name)
    b = Tab(o, 'bob').open(loc, '/')
    ok(until(lambda: len(a.said()['others']) == 1 and len(b.said()['others']) == 1), f'{k.ext}: app: each sees the other is here', (a.said(), b.said()))
    ok(not d.browsed(), f'{k.ext}: app: no browser was opened', d.browsed())
    for x, y in zip(('AA', 'BB'), ('CC', 'DD')):
        k.put(a, 0, x)
        k.put(b, 1, y)
    ok(until(lambda: 'AABB' in k.sees(b, 0) and 'CCDD' in k.sees(a, 1)), f'{k.ext}: app: what one writes comes to the other', (k.sees(b, 0)[:300], k.sees(a, 1)[:300]))
    a.shot(f'{k.ext}-app')
    ok(a.quiet() and b.quiet(), f'{k.ext}: app: it is saved', (a.said(), b.said()))
    ok('AABB' in get() and 'CCDD' in get(), f'{k.ext}: app: the file has both', get())
    a.run('edit.undo')
    ok(until(lambda: 'CCDD' in k.sees(a, 1) and 'AABB' not in k.sees(b, 0)), f'{k.ext}: app: undo takes back only one\'s own')
    a.run('edit.redo')
    ok(until(lambda: 'AABB' in k.sees(b, 0)), f'{k.ext}: app: and redo brings it again')
    o.stop(); k.put(a, 0, 'EE'); time.sleep(1); o.start()
    ok(until(lambda: 'AABBEE' in k.sees(b, 0) and a.said()['phase'] == 'live', 60), f'{k.ext}: app: goes on after osada started again', (a.said(), b.said()))
    # somebody checks it out: read only here
    s, v = o.bob('POST', '/api/checkout', {'loc': loc, 'path': '/', 'days': 1, 'force': True})
    ok(s == 200 and until(lambda: a.said()['write'] is False), f'{k.ext}: app: checked out by the other, it is read only', (s, v, a.said()))
    a.shot(f'{k.ext}-app-locked')
    try:
        k.put(a, 0, 'NO')
    except RuntimeError:
        pass
    a.word = a.word.removesuffix('NO')
    s, v = o.bob('POST', '/api/checkout/end', {'loc': loc, 'path': '/'})
    ok(s == 200 and until(lambda: a.said()['write'] is True) and 'NO' not in k.all(b), f'{k.ext}: app: and writes again after it', (s, v, a.said()))
    # renamed meanwhile
    s, v = o.anna('POST', '/api/mv', {'loc': 'home', 'moves': [{'from': '/' + name, 'to': '/new ' + name}]})
    ok(s == 200 and until(lambda: d.office('new ' + name)), f'{k.ext}: app: renamed, it goes on', d.ask({'state': True})['office'])
    a.name = 'new ' + name
    k.put(a, 0, 'FF')
    # its window closed at once: the file has everything all the same
    ok(a.leave(), f'{k.ext}: app: the window closes')
    ok(until(lambda: 'AABBEEFF' in k.read(o.anna.get('home', 'new ' + name))), f'{k.ext}: app: and the file has everything', k.read(o.anna.get('home', 'new ' + name)))
    ok(until(lambda: d.office(a.name) is None and b.said()['others'] == []), f'{k.ext}: app: nothing of it is left open', (d.ask({'state': True})['office'], b.said()['others']))
    ok(lo(o.anna.get('home', 'new ' + name), k.ext, 'pdf'), f'{k.ext}: app: LibreOffice opens what was saved')
    b.close(); d.close()


def without(o, ok, k):
    """One's own document in the app, the connection going and coming, the programs too."""
    name, get = f'w.{k.ext}', lambda: k.read(o.anna.get('home', f'w.{k.ext}'))
    o.anna.put('home', name, k.make())
    d = Desk(o, 'anna')
    a = d.open('home', name)
    k.put(a, 0, 'AA')
    ok(a.quiet(), f'{k.ext}: app alone: saved', a.said())
    o.stop()
    k.put(a, 0, 'BB')
    time.sleep(28)
    k.put(a, 0, 'CC')
    ok(a.said()['write'] and 'AABBCC' in k.sees(a, 0) and a.said()['phase'] == 'offline', f'{k.ext}: app alone: goes on without osada', a.said())
    a.shot(f'{k.ext}-app-offline')
    ok(a.leave(), f'{k.ext}: app alone: closes without osada', d.log())
    i = d.office(name)
    ok(i and i['pending'] and not i['running'], f'{k.ext}: app alone: what osada has not is kept and shown', i)
    # osada desktop itself starts again, still without
    d.quit(); d.start()
    i = d.office(name)
    ok(i and i['pending'], f'{k.ext}: app alone: also after a start', i)
    a = d.open('home', name)
    ok('AABBCC' in k.sees(a, 0), f'{k.ext}: app alone: opens again without osada', k.sees(a, 0)[:300])
    a.word, a.off = 'AABBCC', 9
    k.put(a, 0, 'DD')
    o.start()
    ok(until(lambda: 'AABBCCDD' in get(), 90, 1), f'{k.ext}: app alone: sent when osada is back', (get(), a.said()))
    ok(a.quiet(), f'{k.ext}: app alone: all is saved', a.said())
    # osada desktop dies under it: the app says so, and its document is the person's
    d.quit('kill')
    time.sleep(1)
    ok(a.alive(), f'{k.ext}: app alone: goes on without osada desktop')
    try:
        a.shot(f'{k.ext}-app-lost')
    except (OSError, RuntimeError) as e:
        ok(False, f'{k.ext}: app alone: still answers', (e, d.log()))
    subprocess.run(['pkill', '-f', APPS], capture_output=True)
    d.start()
    ok(d.office(name) is None, f'{k.ext}: app alone: nothing waits after it', d.ask({'state': True})['office'])
    # quitting osada desktop closes the windows, and all is saved
    a = d.open('home', name)
    a.word, a.off = 'AABBCCDD', 11
    k.put(a, 0, 'EE')
    d.quit()
    ok(until(lambda: not a.alive()), f'{k.ext}: app alone: quitting closes its window')
    ok('AABBCCDDEE' in get(), f'{k.ext}: app alone: and all is saved', get())
    d.close()


def rest(o, ok, k):
    """Who may only read; a comment that waited; deleted under it; apps of another version."""
    name = f'r.{k.ext}'
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'cyril', write=False)['cyril']
    where = {'docx': {'page': 1, 'quote': 'two'}, 'xlsx': {'sheet': 'Sheet1', 'cell': 'A2'}, 'pptx': {'page': 2, 'x': 10, 'y': 20}}[k.ext]
    s, v = o.cyril('POST', f'/api/comments/{loc}/', {'kind': 'add', 'text': 'is this right?', 'anchor': where})
    c, d = Desk(o, 'cyril'), Desk(o, 'anna')
    # (a file that is itself what is shared: its place is the file)
    r = c.open(loc, '/', name=name)
    ok(r.said()['write'] is False, f'{k.ext}: app: only to be read', r.said())
    try:
        k.put(r, 0, 'NO')
    except RuntimeError:
        pass
    a = d.open('home', name)
    waits = lambda: [x for x in o.anna('GET', f'/api/comments/home/{name}')[1]['ops'] if not x.get('applied')]
    ok(until(lambda: not waits(), 40), f'{k.ext}: app: a comment that waited is taken in', waits())
    k.put(a, 0, 'AA')
    ok(until(lambda: 'AA' in k.sees(r, 0)) and 'NO' not in k.all(r), f'{k.ext}: app: who reads sees it', k.sees(r, 0)[:300])
    ok(a.quiet(), f'{k.ext}: app: saved', a.said())
    o.anna('POST', '/api/rm', {'loc': 'home', 'paths': ['/' + name]})
    ok(until(lambda: a.said()['phase'] == 'gone'), f'{k.ext}: app: deleted: it says so', a.said())
    time.sleep(1.5)
    a.shot(f'{k.ext}-app-gone')
    ok(a.leave() and r.leave(), f'{k.ext}: app: and closes')
    ok(d.office(name) is None, f'{k.ext}: app: nothing is left of it', d.ask({'state': True})['office'])
    # the apps of another version than osada's: the browser, and why
    o.anna.put('home', name, k.make())
    d.install('999')
    d.open('home', name, wait=False)
    ok(until(lambda: any(name in u for u in d.browsed()), 10) and any('another version' in n for n in d.notes()), f'{k.ext}: app: another version: opened in the browser', (d.browsed(), d.notes()))
    c.close(); d.close()


def several(o, ok, k):
    """Two documents at once on one computer, and the same one on two."""
    names = [f'{x}.{k.ext}' for x in ('first', 'second')]
    for n in names:
        o.anna.put('home', n, k.make())
    d, e = Desk(o, 'anna'), Desk(o, 'anna')
    a, b, c = d.open('home', names[0]), d.open('home', names[1]), e.open('home', names[0])
    ok(a.pid != b.pid and a.alive() and b.alive(), f'{k.ext}: two documents: two windows')
    k.put(a, 0, 'AA'); k.put(b, 0, 'BB'); k.put(c, 1, 'CC')
    ok(until(lambda: 'AA' in k.sees(c, 0) and 'CC' in k.sees(a, 1)), f'{k.ext}: the same person on two computers: each sees the other', (k.sees(c, 0)[:200], k.sees(a, 1)[:200]))
    ok(a.quiet() and b.quiet() and c.quiet(), f'{k.ext}: all saved', (a.said(), b.said(), c.said()))
    t = [k.read(o.anna.get('home', n)) for n in names]
    ok('AA' in t[0] and 'CC' in t[0] and 'BB' not in t[0] and 'BB' in t[1] and 'AA' not in t[1], f'{k.ext}: each in its own file', t)
    # opened again: the same window
    had = len(os.listdir(d.dir + '/ports'))
    d.open('home', names[0], wait=False)
    time.sleep(1)
    ok(len(os.listdir(d.dir + '/ports')) == had, f'{k.ext}: opened again: no other window')
    # the document closed in the app, not its window: that is the end of it as well
    k.put(b, 0, 'DD')
    time.sleep(0.3)  # (a person closes it in a later frame than they wrote in)
    b.ask('engine.execute', {'command': 'file.close', 'params': {}})
    ok(until(lambda: d.office(names[1]) is None, 40), f'{k.ext}: closed in the app: over', d.office(names[1]))
    ok(until(lambda: 'BBDD' in k.read(o.anna.get('home', names[1]))), f'{k.ext}: and all of it is in the file', k.read(o.anna.get('home', names[1])))
    a.leave(); c.leave(); d.close(); e.close()


if __name__ == '__main__':
    ok, o = Check(), Osada()
    ALL = (both, without, several, rest)
    ONLY = [f for f in ALL if f.__name__ in sys.argv[1:]]
    try:
        for x in [a for a in sys.argv[1:] if a in KINDS] or KINDS:
            for f in ONLY or ALL:
                try:
                    f(o, ok, KINDS[x])
                except Exception as e:  # noqa: BLE001 - the others all the same
                    ok(False, f'{x}: {f.__name__} went to its end', repr(e)[:3000])
                subprocess.run(['pkill', '-f', APPS], capture_output=True)
                if o.proc.poll() is not None:
                    o.start()
    finally:
        o.close(True)
    print(f'{len(ok.bad)} failed')
    sys.exit(bool(ok.bad))
