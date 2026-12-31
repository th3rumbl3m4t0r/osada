"""The office in browsers against a real osada, for each of the three editors: two people in one
file, saving, the file changed by another program, who may only read, no connection, checking out,
osada starting again. (What the engines do with any change at once is tested in office/*/tests.)"""
import base64
import os
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from kit import *  # noqa: E402,F403

PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg=='


class Kind:
    def __init__(self, ext, make, put, sees, read, lines=2):
        # put(tab, who 0|1, word): writes it; sees(tab, who): what stands where that one writes
        self.ext, self.make, self.put, self.sees, self.read, self.lines = ext, make, put, sees, read, lines

    def all(self, t):
        return ' | '.join(self.sees(t, n) for n in range(1 if self.ext == 'docx' else self.lines))


def word_sees(t, n):
    return json.dumps(t.run('document.text'))


def word_put(t, n, w):
    # each at the end of a paragraph of their own
    if not getattr(t, 'at', None):
        t.run('caret.set', pos={'block': n, 'off': getattr(t, 'off', 3)})
        t.at = True
    t.run('text.insert', text=w)


def deck_put(t, n, w):
    if not getattr(t, 'at', None):
        t.run('slide.go', index=n)
        i = t.run('slide.inspect', index=n)
        t.run('text.edit', id=i['shapes'][0]['id'], end=True)
        t.at = True
    t.run('text.insert', text=w)


def grid_put(t, n, w):
    t.word = getattr(t, 'word', '') + w
    t.run('cell.set', cell=f'B{n + 1}', input=t.word)


def grid_sees(t, n):
    # the row where that one writes: A and B
    return ' '.join(str(t.run('cell.get', cell=f'{c}{n + 1}').get('text', '')) for c in 'AB')


KINDS = {
    'docx': Kind('docx', lambda: docx('one', 'two'), word_put, word_sees, lambda b: ' | '.join(docx_text(b))),
    'xlsx': Kind('xlsx', lambda: xlsx([['one'], ['two'], [3, '=A3*2']]), grid_put, grid_sees, lambda b: ' | '.join(' '.join(r) for r in xlsx_text(b)), 3),
    'pptx': Kind('pptx', lambda: pptx('one', 'two'), deck_put, lambda t, n: json.dumps(t.run('slide.inspect', index=n)), lambda b: ' | '.join(pptx_text(b))),
}


def net(t, on):
    """The browser's connection."""
    t.cmd('Network.enable', session=True)
    t.cmd('Network.emulateNetworkConditions', session=True, offline=not on, latency=0, downloadThroughput=-1, uploadThroughput=-1)


def case(o, ok, k):
    name, get = f'a.{k.ext}', lambda: k.read(o.anna.get('home', f'a.{k.ext}'))
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'bob')['bob']
    a = Tab(o, 'anna').open('home', '/' + name)
    b = Tab(o, 'bob').open(loc, '/')  # (a file that is shared is all of its share)
    a.shot(f'{k.ext}-anna')
    ok(until(lambda: len(a.said()['others']) == 1 and len(b.said()['others']) == 1), f'{k.ext}: each sees the other is here')
    for x, y in zip(('AA', 'BB'), ('CC', 'DD')):
        k.put(a, 0, x)
        k.put(b, 1, y)
    ok(until(lambda: 'AABB' in k.sees(b, 0) and 'CCDD' in k.sees(a, 1)), f'{k.ext}: what one writes comes to the other', (k.sees(b, 0)[:300], k.sees(a, 1)[:300]))
    a.shot(f'{k.ext}-both')
    ok(a.quiet() and b.quiet(), f'{k.ext}: it is saved', (a.said(), b.said()))
    t = get()
    ok('AABB' in t and 'CCDD' in t, f'{k.ext}: the file has both', t)
    ok(lo(o.anna.get('home', name), k.ext, 'pdf'), f'{k.ext}: LibreOffice opens what was saved')
    # one's own undo
    a.run('edit.undo')
    ok(until(lambda: 'CCDD' in k.sees(a, 1) and 'AABB' not in k.sees(b, 0)), f'{k.ext}: undo takes back only one\'s own')
    a.run('edit.redo')
    ok(until(lambda: 'AABB' in k.sees(b, 0)), f'{k.ext}: and redo brings it again')
    # osada starts again while both are in it
    o.stop(); k.put(a, 0, 'EE'); time.sleep(1); o.start()
    ok(until(lambda: 'AABBEE' in k.sees(b, 0) and a.said()['phase'] == 'live', 60), f'{k.ext}: goes on after osada started again', (a.said(), b.said()))
    ok(a.quiet(60) and until(lambda: 'AABBEE' in get()), f'{k.ext}: and nothing is lost', get())
    # a shared file is read only without a connection
    net(b, False)
    ok(until(lambda: b.said()['write'] is False, 60, 1), f'{k.ext}: shared: read only without a connection after a while', b.said())
    net(b, True)
    ok(until(lambda: b.said()['write'] is True and b.said()['phase'] == 'live', 60), f'{k.ext}: and goes on with one', b.said())
    # checked out: the others look on
    s, v = o.anna('POST', '/api/checkout', {'loc': 'home', 'path': '/' + name, 'days': 1})
    ok(s == 423, f'{k.ext}: checking out asks first when somebody writes it', (s, v))
    s, v = o.anna('POST', '/api/checkout', {'loc': 'home', 'path': '/' + name, 'days': 1, 'force': True})
    ok(s == 200 and until(lambda: b.said()['write'] is False), f'{k.ext}: checked out, the others only read', (s, v, b.said()))
    s, v = o.anna('POST', '/api/checkout/end', {'loc': 'home', 'path': '/' + name})
    ok(s == 200 and until(lambda: b.said()['write'] is True), f'{k.ext}: and write again after it', (s, v, b.said()))
    a.errors, b.errors = ([e for e in t.errors if not re.search(r'401 .*api/account|ERR_(CONNECTION_REFUSED|INTERNET_DISCONNECTED)', e)] for t in (a, b))
    ok(not a.errors and not b.errors, f'{k.ext}: no errors in the pages', (a.errors[-4:], b.errors[-4:]))
    a.close(); b.close()


def alone(o, ok, k):
    """A file nobody else has: without a connection as with one, over closing and opening too."""
    name = f'own.{k.ext}'
    get = lambda: k.read(o.anna.get('home', name))
    o.anna.put('home', name, k.make())
    t = Tab(o, 'anna').open('home', '/' + name)
    # (the worker has the page and the program from the second time on)
    t.wait('navigator.serviceWorker && navigator.serviceWorker.controller', 20)
    t.open('home', '/' + name)
    k.put(t, 0, 'AA')
    ok(t.quiet(), f'{k.ext}: alone: saved', t.said())
    o.stop()
    k.put(t, 0, 'BB')
    time.sleep(30)
    k.put(t, 0, 'CC')
    ok(t.said()['write'] and 'AABBCC' in k.sees(t, 0), f'{k.ext}: alone: goes on without osada', t.said())
    ok(until(lambda: t.js('!!osadaCraft.kept')), f'{k.ext}: alone: kept on the device')
    time.sleep(5)
    t.at, t.word = None, 'AABBCC'
    t.open('home', '/' + name)
    ok('AABBCC' in k.sees(t, 0), f'{k.ext}: alone: opens again without osada', k.sees(t, 0)[:300])
    o.start()
    ok(until(lambda: 'AABBCC' in get(), 60, 1), f'{k.ext}: alone: sent when osada is back', get())
    t.close()


def outside(o, ok, k):
    """Another program writes the file while somebody has it open: both are in it, here and there."""
    name = f'out.{k.ext}'
    o.anna.put('home', name, k.make())
    t = Tab(o, 'anna').open('home', '/' + name)
    k.put(t, 0, 'MINE')
    ok(t.quiet(), f'{k.ext}: outside: saved', t.said())
    # what another program makes of the file: the second line another one
    o.anna.put('home', name, swap(o.anna.get('home', name), 'two', 'theirs'))
    k.put(t, 0, 'MORE')
    ok(until(lambda: 'theirs' in k.all(t)), f'{k.ext}: outside: their change comes in', k.all(t)[:400])
    ok(t.quiet(40), f'{k.ext}: outside: saved again', t.said())
    f = k.read(o.anna.get('home', name))
    ok('MINEMORE' in f and 'theirs' in f, f'{k.ext}: outside: the file has both', f)
    # renamed meanwhile: it goes on under the new name
    s, v = o.anna('POST', '/api/mv', {'loc': 'home', 'moves': [{'from': '/' + name, 'to': '/new ' + name}]})
    ok(s == 200, f'{k.ext}: outside: renamed', (s, v))
    ok(until(lambda: t.js("document.querySelector('#name').textContent") == 'new ' + name), f'{k.ext}: outside: the page has the new name')
    k.put(t, 0, 'NEW')
    ok(t.quiet() and 'MINEMORENEW' in k.read(o.anna.get('home', 'new ' + name)), f'{k.ext}: outside: and saves there')
    s, _ = o.anna('GET', f'/api/ls/home/{name}')
    ok(s == 404, f'{k.ext}: outside: not under the old one', s)
    # deleted: said, and nothing comes back
    o.anna('POST', '/api/rm', {'loc': 'home', 'paths': ['/new ' + name]})
    ok(until(lambda: t.said()['phase'] == 'gone'), f'{k.ext}: outside: deleted: the page says so', t.said())
    t.close()


def first(o, ok, k):
    """Whoever the file is shared with has it open before its owner, or alone."""
    name = f'first.{k.ext}'
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'bob')['bob']
    b = Tab(o, 'bob').open(loc, '/')
    k.put(b, 0, 'BB')
    ok(b.quiet() and 'BB' in k.read(o.anna.get('home', name)), f'{k.ext}: first: who it is shared with writes it, with nobody else there', b.said())
    a = Tab(o, 'anna').open('home', '/' + name)
    ok(until(lambda: 'BB' in k.sees(a, 0) and len(a.said()['others']) == 1), f'{k.ext}: first: its owner comes to it', k.sees(a, 0)[:300])
    b.load('/shared')
    b.open(loc, '/')
    b.at = None
    ok(b.said()['write'], f'{k.ext}: first: may write again at once', b.said())
    k.put(b, 1, 'DD')
    ok(until(lambda: 'DD' in k.sees(a, 1)) and a.quiet() and b.quiet() and 'DD' in k.read(o.anna.get('home', name)), f'{k.ext}: first: and comes back to it', (a.said(), b.said()))
    a.close()
    b.close()


def looks(o, ok, k):
    """Who may only read, and who only looks on: they see each change, and change nothing."""
    name = f'look.{k.ext}'
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'cyril', write=False)['cyril']
    c = Tab(o, 'cyril').open(loc, '/', ro=True)
    a = Tab(o, 'anna').open('home', '/' + name, ro=True)
    ok(c.said()['write'] is False and a.said()['write'] is False, f'{k.ext}: look: both only look on', (c.said(), a.said()))
    ok(c.js("document.querySelector('#edit').hidden") and not a.js("document.querySelector('#edit').hidden"), f'{k.ext}: look: edit is there for who may')
    for t in (c, a):
        try:
            k.put(t, 0, 'NO')
        except RuntimeError:
            pass
        t.at = None
    time.sleep(1)
    ok('NO' not in k.all(c) and 'NO' not in k.all(a), f'{k.ext}: look: nothing can be changed', k.all(c)[:300])
    a.js("document.querySelector('#edit').click()")
    ok(until(lambda: a.said()['write'] is True), f'{k.ext}: look: edit lets one write', a.said())
    a.word = ''
    k.put(a, 1, 'YES')
    ok(until(lambda: 'YES' in k.all(c)), f'{k.ext}: look: who reads sees it at once', k.all(c)[:300])
    ok(a.quiet() and 'YES' in k.read(o.anna.get('home', name)), f'{k.ext}: look: it is saved')
    a.close(); c.close()


def comments(o, ok, k):
    """Said on osada's page of the file while nobody had it open: in the file once somebody has."""
    name = f'said.{k.ext}'
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'bob', write=False)['bob']
    where = {'docx': {'page': 1, 'quote': 'two'}, 'xlsx': {'sheet': 'Sheet1', 'cell': 'A2'}, 'pptx': {'page': 2, 'x': 10, 'y': 20}}[k.ext]
    s, v = o.bob('POST', f'/api/comments/{loc}/', {'kind': 'add', 'text': 'is this right?', 'anchor': where})
    ok(s == 200, f'{k.ext}: comment: made by who may only read', (s, v))
    t = Tab(o, 'anna').open('home', '/' + name)
    waits = lambda: [x for x in o.anna('GET', f'/api/comments/home/{name}')[1]['ops'] if not x.get('applied')]
    ok(until(lambda: not waits(), 40), f'{k.ext}: comment: taken in', waits())
    ok(t.quiet(), f'{k.ext}: comment: saved', t.said())
    b = o.anna.get('home', name)
    z = zipfile.ZipFile(io.BytesIO(b))
    c = ' '.join(z.read(n).decode(errors='replace') for n in z.namelist() if 'omment' in n or 'authors' in n.lower())
    ok('is this right?' in c and 'Bob' in c, f'{k.ext}: comment: in the file, as Bob\'s', c[:600])
    # one more while it is open: at once
    s, v = o.bob('POST', f'/api/comments/{loc}/', {'kind': 'add', 'text': 'second thought', 'anchor': {**where, **({'cell': 'B1'} if k.ext == 'xlsx' else {})}})
    ok(s == 200 and until(lambda: not waits(), 40), f'{k.ext}: comment: another, while it is open', waits())
    ok(lo(o.anna.get('home', name), k.ext, 'pdf'), f'{k.ext}: comment: LibreOffice opens it')
    t.close()


def papers(o, ok, k):
    """What the editor makes besides the file: a PDF, a copy, a print."""
    name = f'paper.{k.ext}'
    o.anna.put('home', name, k.make())
    t = Tab(o, 'anna').open('home', '/' + name)
    k.put(t, 0, 'AA')
    # what the buttons of each run
    pdf, copy, paper = {
        'docx': (('file.exportPdf', dict(path='paper.pdf')), ('file.saveAs', dict(path='other.docx')), ('ui.print', {})),
        'xlsx': (('file.exportPdf', {}), ('ui.dialog', dict(name='saveAs')), ('ui.printSubmit', {})),
        'pptx': (('app.print', {}), ('app.saveAsDialog', {}), None),
    }[k.ext]
    asked = lambda secs=15: t.wait("document.querySelector('.dlg input, dialog input, .modal input')", secs)
    press = lambda how, n: t.js(f"""(() => {{ const i = document.querySelector('.dlg input, dialog input, .modal input'), d = i.closest('.dlg, dialog, .modal');
        i.value = {json.dumps(n)}; [...d.querySelectorAll('button')].find(b => b.textContent === {json.dumps(how)}).click(); }})()""")
    try:
        t.run(pdf[0], **pdf[1])
    except RuntimeError as e:
        ok(False, f'{k.ext}: a PDF of it', e)
    ok(asked(), f'{k.ext}: a PDF: asks where to')
    t.shot(f'{k.ext}-pdf')
    press('next to it', f'{k.ext} paper.pdf')
    ok(until(lambda: o.anna('GET', f'/api/ls/home/{k.ext}%20paper.pdf')[0] == 200) and o.anna.get('home', f'{k.ext} paper.pdf')[:5] == b'%PDF-', f'{k.ext}: the PDF is next to it')
    t.wait("!document.querySelector('.dlg input, dialog input, .modal input')", 5)
    t.run(copy[0], **copy[1])
    ok(asked(), f'{k.ext}: save as: asks where to')
    # (DeckCraft's own dialog saves in its own format)
    ext = 'deckcraft' if k.ext == 'pptx' else k.ext
    press('next to it', f'other.{ext}')
    other = lambda: (lambda b: k.read(b) if ext == k.ext else b.decode('utf-8', 'replace'))(o.anna.get('home', f'other.{ext}'))
    ok(until(lambda: o.anna('GET', f'/api/ls/home/other.{ext}')[0] == 200) and (ext != k.ext or 'AA' in other()), f'{k.ext}: a copy next to it')
    # what is written after that goes to the file it is
    k.put(t, 0, 'BB')
    t.run('file.save')
    ok(not asked(1), f'{k.ext}: save asks nothing')
    ok(t.quiet() and 'AABB' in k.read(o.anna.get('home', name)) and 'AABB' not in other(), f'{k.ext}: and it is still this file that is written', k.read(o.anna.get('home', name)))
    if paper:
        t.js("window.printed = 0; new MutationObserver(m => m.forEach(x => x.addedNodes.forEach(n => { if (n.tagName === 'IFRAME') window.printed++; }))).observe(document.documentElement, { childList: true, subtree: true })")
        try:
            r = t.run(paper[0], **paper[1])
        except RuntimeError as e:
            r = e
        ok(t.wait('window.printed > 0', 20) or 'CSP' in str(r), f'{k.ext}: print: handed to the browser', (r, t.errors[-3:]))
    ok(not [e for e in t.errors if 'Content Security' in e or 'Refused' in e], f'{k.ext}: nothing of it was refused by the page', t.errors[-4:])
    t.close()


def broken(o, ok, k):
    """What the editor can't open is not touched, and LibreOffice is offered."""
    for what, b in {'rubbish': b'PK\x03\x04 this is no document' * 40, 'empty': b''}.items():
        name = f'{what}.{k.ext}'
        o.anna.put('home', name, b)
        t = Tab(o, 'anna').open('home', '/' + name, wait=False)
        ok(t.wait("document.querySelector('#opening-text.bad')", 60) or (what == 'empty' and t.up(1)), f'{k.ext}: {what}: says it did not open', t.js('document.body.innerText'))
        if what == 'rubbish':
            ok(t.js("[...document.querySelectorAll('#opening-act a')].some(a => a.pathname.includes('office'))") or not t.js('S.me.office'), f'{k.ext}: {what}: LibreOffice is offered', t.js("document.querySelector('#opening').innerText"))
            t.shot(f'{k.ext}-broken')
        time.sleep(3)
        ok(o.anna.get('home', name) == b, f'{k.ext}: {what}: the file is as it was')
        t.close()


def pictures(o, ok, k):
    """A picture one puts in: the other has it, and the file."""
    name = f'pic.{k.ext}'
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'bob')['bob']
    a, b = Tab(o, 'anna').open('home', '/' + name), Tab(o, 'bob').open(loc, '/')
    if k.ext == 'docx':
        a.run('caret.set', pos={'block': 0, 'off': 3})
    a.run('insert.picture', **{'docx': {'data': PNG}, 'xlsx': {'base64': PNG, 'at': 'B2', 'width': 40, 'height': 40}, 'pptx': {'data': PNG, 'name': 'p.png'}}[k.ext])
    ok(a.quiet() and b.quiet(), f'{k.ext}: picture: saved', (a.said(), b.said()))
    of = lambda: [x for x in (lambda z: [z.read(n) for n in z.namelist() if '/media/' in n])(zipfile.ZipFile(io.BytesIO(o.anna.get('home', name)))) if x == base64.b64decode(PNG)]
    ok(of(), f'{k.ext}: picture: the file has it')
    a.close()
    # what the other writes now is the file with it
    k.put(b, 1, 'DD')
    ok(b.quiet() and of() and 'DD' in k.read(o.anna.get('home', name)), f'{k.ext}: picture: the other one saves it too', b.said())
    ok(lo(o.anna.get('home', name), k.ext, 'pdf'), f'{k.ext}: picture: LibreOffice opens it')
    b.close()


def another(o, ok, k):
    """osada was updated while somebody had the file open: their editor is of another version."""
    name = f'old.{k.ext}'
    o.anna.put('home', name, k.make())
    loc = o.share('/' + name, 'bob')['bob']
    s, e = o.bob('POST', '/api/edit/open', {'loc': loc, 'path': '/', 'view': False})
    s2, v = o.bob('POST', '/api/room/join', {'loc': loc, 'path': '/', 'edit': e['id'], 'app': {'docx': 'word', 'xlsx': 'grid', 'pptx': 'deck'}[k.ext], 'shape': 999, 'key': 'old'})
    assert s == s2 == 200 and v.get('room'), (e, v)
    a = Tab(o, 'anna')
    a.open('home', '/' + name, wait=False)
    text = lambda: a.js("document.querySelector('#msg').textContent")
    ok(until(lambda: 'another version' in text(), 60), f'{k.ext}: another version: said', (text(), a.said()))
    ok(a.said()['write'] is False and a.js("document.querySelector('#opening').hidden"), f'{k.ext}: another version: it can be read', a.said())
    a.shot(f'{k.ext}-another')
    o.bob('POST', '/api/edit/close', {'id': e['id']})
    ok(until(lambda: a.said()['phase'] == 'live' and a.said()['write'], 40), f'{k.ext}: another version: once they are gone it goes on', (text(), a.said()))
    k.put(a, 0, 'AA')
    ok(a.quiet() and 'AA' in k.read(o.anna.get('home', name)), f'{k.ext}: another version: and is saved', a.said())
    a.close()


def reserved(o, ok, k):
    """A workbook that asks for a password to be changed: LibreOffice can."""
    if k.ext != 'xlsx':
        return
    z = zipfile.ZipFile(io.BytesIO(k.make()))
    b = packed({n: re.sub(rb'(<workbook[^>]*>)', rb'\1<fileSharing userName="x" reservationPassword="CC1A"/>', z.read(n)) if n == 'xl/workbook.xml' else z.read(n) for n in z.namelist()})
    assert b'reservationPassword' in zipfile.ZipFile(io.BytesIO(b)).read('xl/workbook.xml')
    o.anna.put('home', 'reserved.xlsx', b)
    t = Tab(o, 'anna').open('home', '/reserved.xlsx', wait=False)
    ok(t.wait("document.querySelector('#opening-text.bad')", 60), 'xlsx: reserved: says why it did not open', t.js('document.body.innerText'))
    ok('LibreOffice' in t.js("document.querySelector('#opening').innerText") or not t.js('S.me.office'), 'xlsx: reserved: LibreOffice is offered', t.js("document.querySelector('#opening').innerText"))
    t.shot('xlsx-reserved')
    ok(o.anna.get('home', 'reserved.xlsx') == b, 'xlsx: reserved: the file is as it was')
    t.close()


def together(o, ok, k):
    """Three at once, as fast as the pages can: all have the same in the end, and the file too."""
    name = f'many.{k.ext}'
    o.anna.put('home', name, k.make())
    locs = o.share('/' + name, 'bob', 'cyril')
    ts = [Tab(o, 'anna').open('home', '/' + name), Tab(o, 'bob').open(locs['bob'], '/'), Tab(o, 'cyril').open(locs['cyril'], '/')]
    want = ['', '', '']
    for i in range(12):
        for n, t in enumerate(ts):
            w = 'abc'[n] + chr(97 + i)
            want[n] += w
            k.put(t, min(n, k.lines - 1), w)
    ok(until(lambda: len({k.all(t) for t in ts}) == 1, 40), f'{k.ext}: three: all have the same', [k.all(t)[:300] for t in ts])
    ok(all(t.quiet() for t in ts), f'{k.ext}: three: saved', [t.said() for t in ts])
    f = k.read(o.anna.get('home', name))
    if k.ext == 'xlsx':
        ok(all(w in f for w in want), f'{k.ext}: three: the file has it all', f)
    else:
        ok(all(f.count(c) >= 12 for c in 'abc'), f'{k.ext}: three: the file has it all', f)
    [t.close() for t in ts]


if __name__ == '__main__':
    ok, o = Check(), Osada()
    ALL = (case, first, alone, outside, looks, comments, papers, pictures, broken, another, reserved, together)
    ONLY = [f for f in ALL if f.__name__ in sys.argv[1:]]
    try:
        for k in [a for a in sys.argv[1:] if a in KINDS] or KINDS:
            for f in ONLY or ALL:
                try:
                    f(o, ok, KINDS[k])
                except Exception as e:  # noqa: BLE001 - the others all the same
                    ok(False, f'{k}: {f.__name__} went to its end', repr(e)[:600])
                if o.proc.poll() is not None:
                    o.start()
    finally:
        o.close(True)
    print(f'{len(ok.bad)} failed')
    sys.exit(bool(ok.bad))
