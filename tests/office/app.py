"""osada's own pages with the office in them: which file opens in what, new files, the settings,
checking out in the file list, what was changed without a connection."""
import os
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from kit import *  # noqa: E402,F403
from web import KINDS  # noqa: E402


def at(t, secs=30):
    """Where the browser ended up."""
    return t.js('location.pathname + location.search')


def shows(t, name, path='/files/home/'):
    t.load(path)
    return t.wait(f"[...document.querySelectorAll('table.files a')].some(a => a.textContent === {json.dumps(name)})", 20)


def routes(o, ok, t):
    for n, b in {'a.docx': docx('x'), 'a.xlsx': xlsx([[1]]), 'a.pptx': pptx('x'), 'a.docm': docx('x'), 'a.xlsm': xlsx([[1]]), 'a.ods': b'', 'a.odt': b'', 'a.odp': b'', 'a.doc': b'', 'a.xls': b'', 'a.ppt': b''}.items():
        o.anna.put('home', n, b)
    shows(t, 'a.docx')
    craft = t.js("['docx','xlsx','pptx','docm','xlsm','pptm','ods','odt','odp','doc','xls','ppt','dotx','csv','txt'].filter(e => craftFor('a.' + e))")
    ok(craft == ['docx', 'xlsx', 'pptx'], 'the Craft editors have their own formats, and no others', craft)
    t.load('/view/home/a.docx')
    ok(t.wait("location.pathname === '/craft/open'", 20), 'a document opens in its editor', at(t))
    ok(t.up(), 'and is there')
    t.shot('app-docx')
    t.js("document.querySelector('#close').click()")
    ok(t.wait("location.pathname === '/files/home/'", 20), 'close goes back to its folder', at(t))
    t.load('/view/home/a.docx?page=1')
    ok(t.wait("document.querySelector('.viewwin')", 20) and at(t).startswith('/view/'), '?page=1 is osada\'s page', at(t))
    # the settings
    t.load('/settings')
    ok(t.wait("document.querySelector('input[name=craft]')", 20), 'the settings have a choice')
    t.shot('app-settings')
    t.js("document.querySelector('input[name=craft][value=off]').click()")
    ok(t.js("localStorage.getItem('osada.craft')") == 'off' and t.js("craftFor('a.docx')") is None, 'LibreOffice instead: none of them')
    t.js("document.querySelector('input[name=craft][value=on]').click()")
    ok(t.js("!!craftFor('a.docx')"), 'and back')


def new(o, ok, t):
    for k in ('docx', 'xlsx', 'pptx'):
        shows(t, 'a.docx')
        t.js(f"(() => {{ const s = [...document.querySelectorAll('.toolbar select')].find(s => [...s.options].some(o => o.value === '{k}')); s.value = '{k}'; s.dispatchEvent(new Event('change')); }})()")
        ok(t.wait("document.querySelector('.dlg input, dialog input, .modal input')", 10), f'new {k}: asks for a name')
        t.js(f"(() => {{ const i = document.querySelector('.dlg input, dialog input, .modal input'); i.value = 'fresh.{k}'; [...i.closest('.dlg, dialog, .modal').querySelectorAll('button')].find(b => b.classList.contains('primary')).click(); }})()")
        ok(t.wait("location.pathname === '/craft/open'", 20) and t.up(), f'new {k}: opens', at(t))
        KINDS[k].at = None
        t.at = None
        t.shot(f'app-new-{k}')
        if k == 'docx':
            t.run('text.insert', text='begun')
        elif k == 'xlsx':
            t.run('cell.set', cell='A1', input='begun')
        else:
            i = t.run('slide.inspect', index=0)
            t.run('text.edit', id=i['shapes'][0]['id'], end=True)
            t.run('text.insert', text='begun')
        ok(t.quiet() and 'begun' in KINDS[k].read(o.anna.get('home', 'fresh.' + k)), f'new {k}: written and saved')
        ok(lo(o.anna.get('home', 'fresh.' + k), k, 'pdf'), f'new {k}: LibreOffice opens it')


def checkout(o, ok, t):
    o.anna.put('home', 'mine.docx', docx('one', 'two'))
    loc = o.share('/mine.docx', 'bob')['bob']
    shows(t, 'mine.docx')
    pick = "[...document.querySelectorAll('table.files tr')].find(r => r.textContent.includes('mine.docx')).querySelector('.sz').click()"
    button = lambda w: f"[...document.querySelectorAll('.filewin button')].find(b => b.textContent === {json.dumps(w)} && !b.disabled)"
    t.js(pick)
    ok(t.wait(button('check out'), 10), 'the list offers to check out')
    t.js(button('check out') + '.click()')
    t.wait("document.querySelector('input.num')", 10)
    t.shot('app-checkout')
    t.js("[...document.querySelectorAll('button.primary')].find(b => b.textContent === 'check out').click()")
    ok(t.wait("document.querySelector('.tag.lock')", 10), 'and shows it')
    t.shot('app-checked-out')
    ok(o.anna.file('home', 'mine.docx')['lock']['checkout'], 'osada has it')
    s, _ = o.bob('PUT', f'/api/raw/{loc}/', docx('bob'))
    ok(s in (409, 423), 'nobody else writes it', s)
    s, _ = o.anna('PUT', '/api/raw/home/mine.docx', docx('one', 'mine'))
    ok(s in (200, 201), 'who has it does', s)
    b = Tab(o, 'bob')
    b.load('/shared')
    b.wait("document.body.innerText.includes('mine.docx')", 10)
    b.shot('app-shared')
    b.open(loc, '/')
    ok(b.said()['write'] is False and 'checked it out' in b.js("document.querySelector('#msg').textContent"), 'bob reads it, and sees why', b.js("document.querySelector('#msg').textContent"))
    b.shot('app-looks-on')
    t.js(pick)
    t.wait(button('check in'), 10)
    t.js(button('check in') + '.click()')
    ok(t.wait("!document.querySelector('.tag.lock')", 10), 'checked in from the list')
    ok(until(lambda: b.said()['write'] is True, 30), 'bob can write again, without loading anew', b.said())
    b.close()


def unsent(o, ok, t):
    o.anna.put('home', 'off.xlsx', xlsx([['one']]))
    t.open('home', '/off.xlsx')
    t.wait('navigator.serviceWorker && navigator.serviceWorker.controller', 20)
    shows(t, 'off.xlsx')
    t.open('home', '/off.xlsx')
    o.stop()
    t.run('cell.set', cell='B1', input='far away')
    ok(until(lambda: t.js('!!osadaCraft.kept') and t.js("craftUnsent().then(l => l.length)") == 1, 60, 1), 'without osada: kept on the device')
    ok(shows(t, 'off.xlsx'), 'the file list is there without osada')
    ok(t.js("![...document.querySelectorAll('tr.gone')].some(r => r.textContent.includes('off.xlsx'))"), 'and says the document can be opened')
    t.shot('app-away')
    o.start()
    ok(until(lambda: shows(t, 'off.xlsx') and t.js("!!document.querySelector('.craft-unsent')"), 60, 2), 'with osada again: the list says what it has not got')
    t.shot('app-unsent')
    t.js("document.querySelector('.craft-unsent a').click()")
    ok(t.up() and until(lambda: 'far away' in KINDS['xlsx'].read(o.anna.get('home', 'off.xlsx')), 40, 1), 'opening it sends it', (t.js('osadaCraft.said'), KINDS['xlsx'].read(o.anna.get('home', 'off.xlsx')), t.run('cell.get', cell='B1') if 1 else 0))
    shows(t, 'off.xlsx')
    ok(t.js("!document.querySelector('.craft-unsent')"), 'and then the list has nothing to say')


if __name__ == '__main__':
    ok, o = Check(), Osada()
    ALL = (routes, new, checkout, unsent)
    t = Tab(o, 'anna')
    try:
        for f in [f for f in ALL if f.__name__ in sys.argv[1:]] or ALL:
            try:
                f(o, ok, t)
            except Exception as e:  # noqa: BLE001 - the others all the same
                ok(False, f'{f.__name__} went to its end', repr(e)[:600])
                t.shot(f'app-{f.__name__}-failed')
            if o.proc.poll() is not None:
                o.start()
        bad = [e for e in t.errors if 'ERR_CONNECTION_REFUSED' not in e and 'status of 503' not in e and '/api/account' not in e]
        ok(not bad, 'no errors in the pages', bad[-6:])
        t.close()
    finally:
        o.close(True)
    print(f'{len(ok.bad)} failed')
    sys.exit(bool(ok.bad))
