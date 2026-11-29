"""Round 27 on a drop-in (tests/dropin-ui.sh): who did what, and chat's pictures and files.

    tests/dropin-ui.sh target/release/osada ui_activity.py

Two people in two headless Chromiums (tests/cdp.py): the first admin and bea (made here).
- chat: a picture pasted in, kept with the room, seen by bea (it loads); a small file dropped,
  downloaded by bea as it was; a file over 5 MiB dropped goes to the sender's files (Chat/<room>),
  the folder shared with bea, who opens it from the message; nobody signed out gets a file; a
  message cannot claim a file kept with the room that was not sent with it;
- an editor's opening and closing of a file in the files log, its saves counted there (no line
  each); an administrative change of osada 0.1's pages (an OIDC client) in the admin log with the
  session; requests carry the session and, once its sign-in came, the user;
- the chain of the admin's sign-in: the sign-in, the requests, the editor's lines, the chat files,
  the address; the query page's chain link opens it (a graph, the panes);
- the logs tab: "go to query", the datasets, no query box; the query box's suggestions: datasets
  after "dataset = ", nothing chosen until arrow down, enter takes it, fields after "filter ",
  operators after a field, values from the logs;
- the users page's factors and how long they are unchanged; the users dataset in query;
- no page errors.
"""
import base64
import json
import os
import struct
import sys
import time
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

cdp.BASE, NAME, PW = sys.argv[1:4]
check = cdp.Check()
sys.stdout.reconfigure(line_buffering=True)
ROOM = f"pictures {int(time.time())}"


def png(w=8, h=6):
    raw = b''.join(b'\0' + bytes([200, 40, 40] * w) for _ in range(h))
    def chunk(t, d):
        return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b'')


def browser(name, pw):
    b = cdp.Browser()
    b.cmd('Emulation.setFocusEmulationEnabled', True, enabled=True)
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')")
    b.focus('#si-name')
    b.type(name)
    b.focus('#si-pw')
    b.type(pw)
    b.key('Enter')
    check(f'{name} signs in', b.wait("location.pathname !== '/signin' && !!document.querySelector('#who a.navlink')", 15), b.js('location.href'))
    return b


def call(b, method, path, body=None):
    opt = {'method': method, 'headers': {'x-shelf': '1'}, 'credentials': 'same-origin'}
    if body is not None:
        opt['headers']['content-type'] = 'application/json'
        opt['body'] = json.dumps(body)
    return b.js(f"fetch({json.dumps(path)}, {json.dumps(opt)}).then(async r => ({{ status: r.status, body: await r.text() }}))")


def jcall(b, method, path, body=None):
    r = call(b, method, path, body)
    try:
        r['json'] = json.loads(r['body'])
    except ValueError:
        r['json'] = None
    return r


def ql(b, q, secs=3600):
    now = int(time.time() * 1000)
    r = jcall(b, 'POST', '/api/admin/logs/ql', {'q': q, 'from': now - secs * 1000, 'to': now + 5000, 'limit': 1000})
    if r['status'] != 200:
        return None
    j = r['json']
    return [dict(zip(j['columns'], row)) for row in j['rows']]


def until(f, secs=40):
    end = time.time() + secs
    v = None
    while time.time() < end:
        v = f()
        if v:
            return v
        time.sleep(1)
    return v


def drop_js(sel, files, event='drop'):
    """files: [(name, type, base64 or ('zeros', n))] dropped on (or pasted into) sel"""
    parts = []
    for name, typ, data in files:
        body = f"new Uint8Array({data[1]})" if isinstance(data, tuple) else f"Uint8Array.from(atob({json.dumps(data)}), c => c.charCodeAt(0))"
        parts.append(f"dt.items.add(new File([{body}], {json.dumps(name)}, {{ type: {json.dumps(typ)} }}));")
    ev = ("new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })" if event == 'paste'
          else "new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })")
    return f"(() => {{ const dt = new DataTransfer(); {' '.join(parts)} document.querySelector({json.dumps(sel)}).dispatchEvent({ev}); return true; }})()"


a = browser(NAME, PW)
ov = jcall(a, 'GET', '/api/admin/overview')['json']
root = next(int(k) for k, o in ov['placement']['ous'].items() if o.get('parent') is None)
r = jcall(a, 'POST', '/api/admin/users', {'name': 'bea', 'display': 'Bea', 'ou': root, 'password': 'bea-password-1'})
check('bea is made', r['status'] == 200, r)
b = browser('bea', 'bea-password-1')
try:
    my_sid = jcall(a, 'GET', '/api/account')['json']['sid']
    check('a session id is 32 hex', len(my_sid) == 32 and all(c in '0123456789abcdef' for c in my_sid), my_sid)

    # ---- chat: a room, a picture pasted, a small file dropped, a big one shared
    r = jcall(a, 'POST', '/api/chat/rooms', {'name': ROOM, 'members': ['bea']})
    room = r['json']['id']
    a.load(f'/chat?room={room}')
    check('the room opens with an attach button', a.wait("!!document.querySelector('#chat-compose') && !!document.querySelector('.chat-compose button.attach')", 15))
    pic = base64.b64encode(png()).decode()
    a.js(drop_js('#chat-compose', [('dot.png', 'image/png', pic)], 'paste'))
    check('a pasted picture shows in the room', a.wait("[...document.querySelectorAll('#chat-log .chat-pic img')].some(i => i.complete && i.naturalWidth === 8)", 20), a.text('#chat-log'))
    b.load(f'/chat?room={room}')
    check('bea sees the picture, loaded', b.wait("[...document.querySelectorAll('#chat-log .chat-pic img')].some(i => i.complete && i.naturalWidth === 8)", 20), b.text('#chat-log'))
    note = base64.b64encode('a small note\nwith two lines\n'.encode()).decode()
    a.js(drop_js('#chat-pane', [('note.txt', 'text/plain', note)]))
    check('bea gets the dropped file as a download', b.wait("[...document.querySelectorAll('#chat-log a.chat-file')].some(x => x.textContent.includes('note.txt') && x.hasAttribute('download'))", 20), b.text('#chat-log'))
    href = b.js("[...document.querySelectorAll('#chat-log a.chat-file')].find(x => x.textContent.includes('note.txt')).getAttribute('href')")
    got = b.js(f"fetch({json.dumps(href)}).then(async r => [r.status, r.headers.get('content-type'), r.headers.get('content-disposition'), await r.text()])")
    check('it is the file, as an attachment, never run', got[0] == 200 and got[1] == 'application/octet-stream' and got[2].startswith('attachment') and got[3] == 'a small note\nwith two lines\n', got)
    anon = b.js(f"fetch({json.dumps(href)}, {{ credentials: 'omit', cache: 'no-store' }}).then(r => r.status)")
    check('nobody signed out gets it', anon == 401, anon)
    forged = call(a, 'POST', f'/api/chat/rooms/{room}/do', {'op': 'say', 'text': '', 'files': [{'kind': 'file', 'name': 'x', 'size': 1, 'hash': 'a' * 64, 'node': 'home'}]})
    check('a message cannot claim a file it did not send', forged['status'] == 400, forged)
    a.js(drop_js('#chat-pane', [('big.bin', 'application/octet-stream', ('zeros', 6 << 20))]))
    check('bea sees the big file, in the sender\'s files', b.wait("[...document.querySelectorAll('#chat-log a.chat-file.shared')].some(x => x.textContent.includes('big.bin'))", 40), b.text('#chat-log'))
    folder = f'Chat/{ROOM}'
    size = a.js(f"fetch('/api/ls/home/' + {json.dumps(folder)}.split('/').map(encodeURIComponent).join('/')).then(r => r.json()).then(j => (j.items || j.entries || j.files || []).filter(e => e.name === 'big.bin').map(e => e.size)[0])")
    check('the big file is in the sender\'s Chat folder', size == 6 << 20, size)
    shares = jcall(b, 'GET', '/api/shares')['json']
    check('the room\'s folder is shared with bea', any(s.get('path', '').strip('/') == folder for s in shares.get('with_me', [])), shares)
    b.js("[...document.querySelectorAll('#chat-log a.chat-file.shared')].find(x => x.textContent.includes('big.bin')).click()")
    check('bea opens it from the message', b.wait("location.pathname.startsWith('/view/s') && location.pathname.endsWith('/big.bin')", 15), b.js('location.href'))

    # ---- an editor: open and close, saves counted
    a.js("fetch('/api/raw/home/notes.md', { method: 'PUT', headers: { 'x-shelf': '1' }, body: 'hello\\n' }).then(r => r.status)")
    a.load('/edit/home/notes.md')
    check('the editor opens', a.wait("!!document.querySelector('textarea')", 20))
    a.js("(() => { const t = document.querySelector('textarea'); t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()")
    a.type('one more line ')
    time.sleep(7)
    a.type('and another ')
    time.sleep(7)
    # back to the folder, as the editor's own way out does (the page stays: the editor closes)
    a.go('/files/home/')
    time.sleep(1)
    lines = until(lambda: (lambda r: r if r and any(x['op'] == 'close' for x in r) else None)(ql(a, 'dataset = files | filter path = "/notes.md" | fields _time, op, saves, how, sid | sort _time asc')), 45) or []
    ops = [x['op'] for x in lines]
    check('the files log has the editor opening and closing the file', 'open' in ops and 'close' in ops, lines)
    close = next((x for x in lines if x['op'] == 'close'), {})
    check('its saves are counted in the close, not a line each', (close.get('saves') or 0) >= 1 and ops.count('write') == 0, lines)
    check('the editor\'s lines say the session', close.get('sid') == my_sid, close)
    on_disk = a.js("fetch('/api/raw/home/notes.md', { cache: 'no-store' }).then(r => r.text())")
    check('and the file was saved', 'and another' in on_disk, on_disk)

    # ---- an administrative change of osada 0.1's pages, in the admin log
    r = call(a, 'POST', '/api/oidc/clients', {'name': 'testapp', 'redirect_uris': 'https://app.example/cb'})
    check('an OIDC client is made', r['status'] == 200, r)
    rows = until(lambda: ql(a, 'dataset = admin | filter event = "oidc_clients_changed" | fields actor_name, sid, target, _raw'), 40) or []
    check('the admin log has it, with who and the session', rows and rows[0]['actor_name'] == NAME and rows[0]['sid'] == my_sid and rows[0]['target'] == '/api/oidc/clients', rows)
    check('without the client\'s secret', rows and 'secret' not in json.loads(rows[0]['_raw']).get('changes', {}) or 'secret": "…' in (rows[0]['_raw'] if rows else ''), rows)

    # ---- someone's own changes besides files: an API key
    r = jcall(a, 'POST', '/api/keys', {'name': 'backup script', 'loc': 'home', 'path': 'Chat', 'write': False})
    check('an API key is made', r['status'] == 200, r)
    rows = until(lambda: ql(a, 'dataset = actions | filter event = "api_key_changed" | fields user, sid, target, detail'), 40) or []
    check('it is an action of the session', rows and rows[0]['user'] == NAME and rows[0]['sid'] == my_sid and 'backup script' in (rows[0]['detail'] or ''), rows)
    check('its secret is not in the logs', r['json'] and not any((r['json'].get('key') or r['json'].get('token') or 'none-such') in (x['detail'] or '') for x in rows), rows)

    # ---- requests carry the session and its user
    rows = until(lambda: (lambda r: r if r and {x['user'] for x in r} >= {NAME, 'bea'} else None)(ql(a, 'dataset = http | filter sid != "" | stats count() as n by user, sid')), 40) or []
    check('requests carry the session, and its user', rows and {x['user'] for x in rows} >= {NAME, 'bea'}, rows)
    acts = until(lambda: ql(a, f'dataset = actions | filter sid = "{my_sid}" | fields event, app, target, detail'), 30) or []
    check('the chat files are actions of the session', {'chat_file'} <= {x['event'] for x in acts}, acts)

    # ---- the chain of the admin's sign-in, by the API and on the page
    c = jcall(a, 'POST', '/api/admin/logs/chain', {'sid': my_sid})['json']
    check('the chain has the sign-in', any(x['event'] == 'sign_in' and x['name'] == NAME for x in c['auth']), c.get('auth'))
    check('its requests, files and actions', len(c['http']) > 10 and {'open', 'close'} <= {x['op'] for x in c['files']} and any(x['event'] == 'chat_file' for x in c['actions']),
          (len(c['http']), [x['op'] for x in c['files']], [x['event'] for x in c['actions']]))
    check('and where it came from', '127.0.0.1' in {x['addr'] for x in c['addrs']}, c['addrs'])
    check('another session\'s chain is not this one', jcall(a, 'POST', '/api/admin/logs/chain', {'sid': 'f' * 32})['json']['http'] == [])

    # ---- the logs tab: settings, datasets, the way to query
    a.load('/admin/logs')
    check('the logs tab has "go to query"', a.wait("!!document.getElementById('go-query')", 15))
    check('the logs tab runs no queries', a.js("!document.querySelector('textarea.ql')") and a.wait("document.body.textContent.includes('datasets')", 10))
    check('every user action can be switched on', a.wait("!!document.getElementById('every-action')", 5))
    a.js("document.getElementById('go-query').click()")
    check('go to query opens the query page', a.wait("location.pathname === '/admin/query' && !!document.querySelector('textarea.ql')", 15))
    a.wait("document.body.textContent.includes('Each line has _time')", 15)
    a.js("(() => { const t = document.querySelector('textarea.ql'); t.value = ''; t.focus(); return true; })()")
    a.type('dataset = ht')
    check('"dataset = ht" offers http', a.wait("[...document.querySelectorAll('.ql-dd .opt')].some(o => o.querySelector('.v').textContent === 'http') && !document.querySelector('.ql-dd').hidden", 10), a.js("document.querySelector('.ql-dd').textContent"))
    check('nothing is chosen until the user chooses', a.js("!document.querySelector('.ql-dd .opt.sel')"))
    a.key('ArrowDown')
    check('arrow down chooses the first', a.wait("!!document.querySelector('.ql-dd .opt.sel')", 5))
    a.key('Enter')
    check('enter takes it', a.wait("document.querySelector('textarea.ql').value === 'dataset = http '", 5), a.js("document.querySelector('textarea.ql').value"))
    a.type('| filter ')
    check('"filter " offers the fields', a.wait("(() => { const v = [...document.querySelectorAll('.ql-dd .opt .v')].map(o => o.textContent); return v.includes('status') && v.includes('client'); })()", 10),
          a.js("document.querySelector('.ql-dd').textContent"))
    check('still nothing chosen', a.js("!document.querySelector('.ql-dd .opt.sel')"))
    a.type('status ')
    check('a field offers the operators', a.wait("(() => { const v = [...document.querySelectorAll('.ql-dd .opt .v')].map(o => o.textContent); return ['=', '!=', 'contains'].every(x => v.includes(x)); })()", 10),
          a.js("document.querySelector('.ql-dd').textContent"))
    a.type('= ')
    check('an operator offers what the logs hold', a.wait("[...document.querySelectorAll('.ql-dd .opt .v')].some(o => o.textContent === '200')", 10), a.js("document.querySelector('.ql-dd').textContent"))
    a.key('Enter')
    check('enter with nothing chosen takes nothing', a.wait("document.querySelector('textarea.ql').value.startsWith('dataset = http | filter status = \\n') || document.querySelector('.ql-dd').hidden", 5),
          a.js("document.querySelector('textarea.ql').value"))
    a.js("(() => { const t = document.querySelector('textarea.ql'); t.value = ''; t.focus(); return true; })()")
    a.type('dataset = ')
    check('"dataset = " offers every dataset', a.wait("(() => { const v = [...document.querySelectorAll('.ql-dd .opt .v')].map(o => o.textContent); return ['auth', 'admin', 'http', 'files', 'actions', 'users'].every(x => v.includes(x)); })()", 10),
          a.js("document.querySelector('.ql-dd').textContent"))
    a.key('Escape')
    a.js("(() => { const t = document.querySelector('textarea.ql'); t.value = 'dataset = auth | filter event = \"sign_in\" | fields _time, name, sid, addr'; return true; })()")
    a.js("[...document.querySelectorAll('button')].find(x => x.textContent === 'run').click()")
    check('a sign-in line has its chain', a.wait("document.querySelectorAll('#ql-out a.chainlink').length >= 2", 15), a.text('#ql-out'))
    a.js(f"[...document.querySelectorAll('#ql-out a.chainlink')].find(x => x.getAttribute('href').endsWith({json.dumps(my_sid)})).click()")
    check('the chain opens', a.wait(f"location.pathname === '/admin/chain/{my_sid}'", 10), a.js('location.href'))
    check('with its graph', a.wait("!!document.querySelector('#chain-graph canvas')", 20))
    check('the sign-in at the left', a.wait(f"document.querySelector('.chain-left').textContent.includes('the sign-in') && document.querySelector('.chain-left').textContent.includes({json.dumps(NAME)})", 10), a.text('.chain-left'))
    check('what it did below', a.wait("[...document.querySelectorAll('.chain-lower .tabs a')].some(t => /^requests [1-9]/.test(t.textContent))", 10), a.text('.chain-lower'))
    a.js("[...document.querySelectorAll('.chain-lower .tabs a')].find(t => t.textContent.startsWith('files')).click()")
    check('its files tab has the editor\'s lines', a.wait("document.querySelector('.chain-lower').textContent.includes('/notes.md')", 10), a.text('.chain-lower'))

    # ---- the users page: factors, how long unchanged; the users dataset
    a.load('/admin/users')
    check('the users page shows factors', a.wait("[...document.querySelectorAll('table.grid td')].some(td => td.textContent === 'password')", 15), a.text('#app')[:800])
    check('and how long they are unchanged', a.wait("[...document.querySelectorAll('table.grid td')].some(td => /^password \\d+ (sec\\.|min\\.)/.test(td.textContent))", 10))
    rows = ql(a, 'dataset = users | fields name, factors, password_days, state | sort name') or []
    check('the users dataset has them', {x['name'] for x in rows} >= {NAME, 'bea'} and all(x['factors'] == 'password' and x['password_days'] == 0 for x in rows), rows)

    # (refusals the test asks for, and the sign-in page's "who am I", are not errors of the page)
    errors = [e for e in a.errors + b.errors if not (e.startswith('log: Failed to load resource') and ('/api/account' in e or '/do' in e or ('401' in e and '/files/' in e)))]
    check('no page errors', not errors, errors)
finally:
    a.close()
    b.close()
sys.exit(check.done())
