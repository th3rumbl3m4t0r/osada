"""tests/ui_chat.py on a fresh drop-in (tests/dropin-ui.sh): two people made by the first admin,
their sign-ins in files as `osada rescue` writes them, then ui_chat.py.

    tests/dropin-ui.sh target/release/osada chat_dropin.py
"""
import json
import os
import subprocess
import sys
import urllib.request

BASE, NAME, PW, WORK = sys.argv[1:5]
HERE = os.path.dirname(os.path.abspath(__file__))
jar = {}


def call(method, path, body=None):
    h = {'x-shelf': '1', 'content-type': 'application/json'}
    if jar:
        h['cookie'] = '; '.join(f'{k}={v}' for k, v in jar.items())
    req = urllib.request.Request(BASE + path, data=json.dumps(body).encode() if body is not None else None, method=method, headers=h)
    with urllib.request.urlopen(req) as r:
        for c in r.headers.get_all('set-cookie') or []:
            k, v = c.split(';')[0].split('=', 1)
            jar[k] = v
        return json.loads(r.read() or b'{}')


call('POST', '/api/signin', {'name': NAME, 'password': PW})
ov = call('GET', '/api/admin/overview')
root = next(int(k) for k, o in ov['placement']['ous'].items() if o.get('parent') is None)
files = []
for who in ('anna', 'ben'):
    pw = f'{who}-password-1'
    call('POST', '/api/admin/users', {'name': who, 'display': who.title(), 'ou': root, 'password': pw})
    p = os.path.join(WORK, f'chat-{who}.txt')
    open(p, 'w').write(f'user: {who}\npassword: {pw}\n')
    files.append(p)
sys.exit(subprocess.call([sys.executable, '-I', os.path.join(HERE, 'ui_chat.py'), BASE, *files]))
