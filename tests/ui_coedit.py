"""Round 25: every editor saves by itself and takes in what others save, like the spreadsheet,
on a drop-in (tests/dropin-ui.sh). Two browsers (two sessions) have the same file open:

    tests/dropin-ui.sh target/release/osada ui_coedit.py

- text, markdown: no save button, "saves by itself"; A and B change different lines at once:
  both end up with both changes, so does the file; B's cursor stays where it was (shifted by A's
  text above it); both change the same line in different places: both changes (by character);
- csv: different rows, and different cells of one row, at once: all of them, in both and in the file;
- odt, rtf: A types into the first paragraph, B into the last, at once: both, in both and in the file;
- odp: A duplicates a slide while B types into a text box of the last one: both;
- ods (the spreadsheet, now on the same loop): different cells at once: both;
- leaving right after typing: saved on the way out, no "changes are lost" question;
- no page errors.
"""
import json
import os
import sys
import time
import zipfile
import io

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

cdp.BASE, NAME, PW = sys.argv[1:4]
check = cdp.Check()
sys.stdout.reconfigure(line_buffering=True)
FX = '/root/shelf-dev/fixtures/gen/'


def put(b, name, data):
    """a file into the admin's home, through the browser (bytes as a list)"""
    arr = json.dumps(list(data))
    st = b.js(f"fetch('/api/raw/home/{name}', {{method: 'PUT', headers: {{'x-shelf': '1'}}, body: new Uint8Array({arr})}}).then(r => r.status)")
    assert st in (200, 201), (name, st)


def get(b, name):
    return b.js(f"fetch('/api/raw/home/{name}', {{cache: 'no-store'}}).then(r => r.text())")


def get_bytes(b, name):
    return bytes(b.js(f"fetch('/api/raw/home/{name}', {{cache: 'no-store'}}).then(r => r.arrayBuffer()).then(a => Array.from(new Uint8Array(a)))"))


# every error the pages report (a toast), kept in the tab's session storage (pages reload) for the end
HOOK = ("if (!window.__hooked) { window.__hooked = true; const f0 = fail; fail = e => { const l = JSON.parse(sessionStorage.getItem('fails') || '[]'); "
        "l.push(String((e && e.message) || e)); sessionStorage.setItem('fails', JSON.stringify(l)); f0(e); }; }")


def opened(b, name, sel):
    b.js(HOOK)
    b.go(f'/edit/home/{name}')
    return b.wait(f"!!document.querySelector({json.dumps(sel)})", 15)


def settle(*bs, secs=30, cond=None):
    """until cond holds (or the time is up)"""
    end = time.time() + secs
    while time.time() < end:
        if cond():
            return True
        time.sleep(0.5)
    return False


A, B = cdp.Browser(), cdp.Browser()
try:
    for b in (A, B):
        b.login(NAME, PW)
        b.js("localStorage.setItem('osada.lang', 'en'); localStorage.setItem('shelf.lang', 'en')")
        b.load('/files/home/')
        b.wait("!!document.querySelector('#app')", 10)
        # every error the pages report (a toast), kept for the end

    # ---- text
    put(A, 'a.txt', b'one\ntwo\nthree\nfour\nfive\n')
    for b in (A, B):
        check(f"text: open ({'A' if b is A else 'B'})", opened(b, 'a.txt', 'textarea.src'))
    check("text: no save button, 'saves by itself'", A.js("[...document.querySelectorAll('.editwin .titlebar button')].every(x => x.hidden || x.textContent !== 'save') && document.querySelector('.editwin .titlebar').textContent.includes('saves by itself')"))
    TA = "document.querySelector('textarea.src')"
    ins = lambda b, at, t: b.js(f"(() => {{ const ta = {TA}; ta.focus(); ta.setSelectionRange({at}, {at}); document.execCommand('insertText', false, {json.dumps(t)}); return ta.value; }})()")
    ins(A, 3, ' A')                      # line 1
    ins(B, len('one\ntwo\nthree\nfour\nfive'), ' B')   # line 5, B's cursor after it
    want = 'one A\ntwo\nthree\nfour\nfive B\n'
    ok = settle(cond=lambda: A.js(f"{TA}.value") == want and B.js(f"{TA}.value") == want and get(A, 'a.txt') == want)
    check("text: different lines at once: both have both, so does the file", ok, (A.js(f"{TA}.value"), B.js(f"{TA}.value"), get(A, 'a.txt')))
    cur = B.js(f"{TA}.selectionStart")
    check("text: B's cursor stayed after its ' B' (moved by A's two characters)", cur == len('one A\ntwo\nthree\nfour\nfive B'), cur)
    # the same line, different places: by character
    time.sleep(1)
    ins(A, len('one A\ntwo\nthree'), '-a')       # the end of "three"
    ins(B, len('one A\ntwo\n'), 'T')             # its start
    want2 = 'one A\ntwo\nTthree-a\nfour\nfive B\n'
    ok = settle(cond=lambda: A.js(f"{TA}.value") == want2 and B.js(f"{TA}.value") == want2 and get(A, 'a.txt') == want2)
    check("text: the same line changed by both, in different places: both changes", ok, (A.js(f"{TA}.value"), B.js(f"{TA}.value"), get(A, 'a.txt')))

    # ---- markdown, and leaving right after typing
    put(A, 'n.md', b'# title\n\nfirst\n\nlast\n')
    for b in (A, B):
        opened(b, 'n.md', 'textarea.src')
    ins(A, len('# title\n\nfirst'), ' (A)')
    ins(B, len('# title\n\nfirst\n\nlast'), ' (B)')
    want = '# title\n\nfirst (A)\n\nlast (B)\n'
    ok = settle(cond=lambda: get(A, 'n.md') == want and A.js(f"{TA}.value") == want and B.js(f"{TA}.value") == want)
    check("markdown: both changes, in both and in the file", ok, (get(A, 'n.md'), A.js(f"{TA}.value"), B.js(f"{TA}.value")))
    ins(A, 0, 'x')
    A.js("document.querySelector('.editwin .titlebar').querySelectorAll('button').forEach(x => { if (x.textContent === 'close') x.click(); })")
    left = A.wait("location.pathname === '/files/home/'", 10)
    check("leaving right after typing: saved on the way, no question", left and not A.js("!!document.querySelector('.dlg')") and get(A, 'n.md') == 'x' + want, (A.js('location.pathname'), get(A, 'n.md')))
    B.go('/files/home/')

    # ---- csv
    put(A, 'a.csv', b'h1,h2\n1,2\n3,4\n5,6\n')
    for b in (A, B):
        check(f"csv: open ({'A' if b is A else 'B'})", opened(b, 'a.csv', '.csv-scroll .c'))

    def cell(b, down, right, text):
        b.focus('.csv-scroll')
        for _ in range(down):
            b.key('ArrowDown')
        for _ in range(right):
            b.key('ArrowRight')
        b.type(text)
        b.key('Enter')
    # the cursor starts on the first data row (h1,h2 is the header)
    cell(A, 0, 0, '10')        # row "1,2" -> 10,2
    cell(B, 2, 1, '60')        # row "5,6" -> 5,60
    want = 'h1,h2\n10,2\n3,4\n5,60\n'
    cells = lambda b: b.js("[...document.querySelectorAll('.csv-scroll .c')].map(c => c.textContent).filter(Boolean).join(' ')")
    ok = settle(cond=lambda: get(A, 'a.csv') == want)
    check("csv: different rows at once: both in the file", ok, get(A, 'a.csv'))
    ok = settle(cond=lambda: all(cells(b).split() == ['10', '2', '3', '4', '5', '60'] for b in (A, B)))
    check("csv: ... and in both grids", ok, (cells(A), cells(B)))
    # one row, different cells: by cell (opened afresh: the cursor back on the first data row)
    for b in (A, B):
        b.go('/files/home/')
        opened(b, 'a.csv', '.csv-scroll .c')
    time.sleep(1)
    cell(A, 1, 0, '30')        # row "3,4" -> 30,4
    cell(B, 1, 1, '40')        # the same row -> 3,40
    want = 'h1,h2\n10,2\n30,40\n5,60\n'
    ok = settle(cond=lambda: get(A, 'a.csv') == want and all(cells(b).split() == ['10', '2', '30', '40', '5', '60'] for b in (A, B)))
    check("csv: one row, different cells at once: by cell, both", ok, (get(A, 'a.csv'), cells(A), cells(B)))

    # ---- documents: odt and rtf
    PAGE = "document.querySelector('.rich-page')"
    def type_in(b, which, t):
        """t at the end of paragraph `which` (0 first, -1 last) of the page"""
        return b.js(f"""(() => {{ const ps = [...{PAGE}.children].filter(n => n.textContent.trim()); const p = ps[{which} < 0 ? ps.length + {which} : {which}];
          {PAGE}.focus(); const r = document.createRange(); r.selectNodeContents(p); r.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(r);
          document.execCommand('insertText', false, {json.dumps(t)}); return p.textContent; }})()""")
    docs = {'d.odt': open(FX + 'test.odt', 'rb').read(),
            'd.rtf': b'{\\rtf1\\ansi{\\fonttbl\\f0 Arial;}\\f0\\fs24 First paragraph.\\par Second paragraph.\\par Third paragraph.\\par}'}
    for name, data in docs.items():
        put(A, name, data)
        for b in (A, B):
            check(f"{name}: open ({'A' if b is A else 'B'})", opened(b, name, '.rich-page'))
        type_in(A, 0, ' [from A]')
        type_in(B, -1, ' [from B]')
        both = lambda b: b.js(f"{PAGE}.textContent.includes('[from A]') && {PAGE}.textContent.includes('[from B]')")
        clean = lambda b: b.js("document.querySelector('.editwin .dirty').textContent") == ''
        ok = settle(secs=40, cond=lambda: both(A) and both(B) and clean(A) and clean(B))
        check(f"{name}: A in the first paragraph, B in the last, at once: both have both", ok, (A.js(f"{PAGE}.textContent.slice(0, 300)"), B.js(f"{PAGE}.textContent.slice(-300)")))
        # the file: opened fresh in A
        A.js("window.__old = 1; location.reload()")
        A.wait(f"!window.__old && typeof fail === 'function' && !!{PAGE}", 20)
        A.js(HOOK)
        check(f"{name}: ... and the file", A.wait(f"{PAGE}.textContent.includes('[from A]') && {PAGE}.textContent.includes('[from B]')", 10), A.js(f"{PAGE}.textContent.slice(0, 200)"))
        # the first paragraph stays one paragraph: nothing doubled
        n = A.js(f"{PAGE}.textContent.split('[from A]').length - 1"), A.js(f"{PAGE}.textContent.split('[from B]').length - 1")
        check(f"{name}: ... each once", n == (1, 1), n)

    # ---- slides: odp
    put(A, 's.odp', open(FX + 'test.odp', 'rb').read())
    for b in (A, B):
        check(f"odp: open ({'A' if b is A else 'B'})", opened(b, 's.odp', '.slide-rail .slide-thumb'))
    nslides = lambda b: b.js("document.querySelectorAll('.slide-rail .slide-thumb').length")
    n0 = nslides(A)
    # B types into a text box of the last slide
    B.js("document.querySelectorAll('.slide-rail .slide-thumb')[document.querySelectorAll('.slide-rail .slide-thumb').length - 1].click()")
    time.sleep(0.5)
    started = B.js("""(() => { const el = [...document.querySelectorAll('.slide-stage-x .shp')].find(e => !e.classList.contains('under') && e.querySelector('.shp-text'));
      if (!el) return false; el.dispatchEvent(new MouseEvent('dblclick', {bubbles: true, button: 0})); return !!document.querySelector('.shp-text[contenteditable=true]'); })()""")
    B.js("document.execCommand('insertText', false, ' [B was here]')")
    # A duplicates the first slide
    A.js("[...document.querySelectorAll('.slides-bar button')].find(x => x.textContent === 'duplicate').click()")
    has_b = lambda b: b.js("[...document.querySelectorAll('.slide-rail .slide-thumb')].some(t => t.textContent.includes('[B was here]'))")
    ok = settle(secs=40, cond=lambda: nslides(A) == n0 + 1 and nslides(B) == n0 + 1 and has_b(A) and has_b(B))
    check("odp: A duplicates a slide while B types on the last: both have both", started and ok, (started, n0, nslides(A), nslides(B), has_b(A), has_b(B)))
    check("odp: ... B still typing in its text box", B.js("!!document.querySelector('.shp-text[contenteditable=true]')"))
    data = get_bytes(A, 's.odp')
    content = zipfile.ZipFile(io.BytesIO(data)).read('content.xml').decode()
    check("odp: ... and the file", content.count('<draw:page ') == n0 + 1 and '[B was here]' in content, (content.count('<draw:page '), n0))

    # ---- the spreadsheet: on the same loop
    ods = None
    for cand in ('/root/shelf-dev/fixtures/gen/test.ods', '/root/shelf-dev/data/users/alice/test.ods'):
        if os.path.exists(cand):
            ods = open(cand, 'rb').read()
            break
    if ods:
        put(A, 'c.ods', ods)
        for b in (A, B):
            check(f"ods: open ({'A' if b is A else 'B'})", opened(b, 'c.ods', '.csv-scroll .c'))
        CELLS = "[...document.querySelectorAll('.csv-scroll .c')].map(c => c.textContent)"
        cell(A, 3, 0, 'alpha-A')
        cell(B, 4, 1, 'beta-B')
        ok = settle(secs=40, cond=lambda: all('alpha-A' in b.js(CELLS) and 'beta-B' in b.js(CELLS) for b in (A, B)) and A.js("document.querySelector('.editwin .dirty').textContent") == '')
        check("ods: different cells at once: both have both", ok, (A.js(CELLS)[:40], B.js(CELLS)[:40]))
    else:
        check("ods: a fixture to test with", False, 'no test.ods')

    fails = json.loads(A.js("sessionStorage.getItem('fails') || '[]'")) + json.loads(B.js("sessionStorage.getItem('fails') || '[]'"))
    check("no errors reported (toasts)", not fails, fails)
    # a 412 is the merge's way in; the 401 is osada 0.2's header asking before the sign-in
    errs = [e for e in A.errors + B.errors if 'favicon' not in e and '412' not in e and not ('401' in e and '/api/account' in e)]
    check("no page errors", not errs, errs)
finally:
    A.close()
    B.close()
check.done()
