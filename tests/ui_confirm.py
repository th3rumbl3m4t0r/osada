"""Round 66: a second factor is added or taken off, and the password changed, by who knows the password:
the page asks for it when the sign-in is not a new one. A node of its own, started again in between (what
it knows of a new sign-in is gone then, the session is not), in headless Chromium.

    python3 -I tests/ui_confirm.py target/release/osada
"""
import json, os, shutil, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

B = os.path.abspath(sys.argv[1])
T = tempfile.mkdtemp(prefix='uiconf-', dir='/var/tmp')
PORT = 18936
cdp.BASE = f'http://127.0.0.1:{PORT}'
check = cdp.Check()


def start():
    env = dict(os.environ, OSADA_DATA=T + '/home', OSADA_BIND=f'127.0.0.1:{PORT}', OSADA_LINK_BIND=f'127.0.0.1:{PORT + 1}', OSADA_NODE='home')
    p = subprocess.Popen([B, 'serve'], env=env, stdout=open(T + '/log', 'a'), stderr=subprocess.STDOUT)
    for _ in range(100):
        time.sleep(0.2)
        if subprocess.run(['curl', '-sf', '-o', '/dev/null', cdp.BASE + '/signin']).returncode == 0:
            break
    return p


os.makedirs(T + '/home')
p = start()
b = cdp.Browser()
try:
    pw = next(l for l in open(T + '/home/node/first-admin') if 'password' in l).split(':', 1)[1].strip()
    b.cmd('Emulation.setFocusEmulationEnabled', True, enabled=True)
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')")
    b.focus('#si-name'); b.type('admin'); b.focus('#si-pw'); b.type(pw); b.key('Enter')
    check('signs in', b.wait("location.pathname !== '/signin'", 15))
    TOTP = "[...document.querySelectorAll('button')].find(x => x.textContent === 'set up TOTP')"
    b.load('/account')
    check('the account page', b.wait(f"!!({TOTP})", 10), b.text('main')[:600])
    b.js(f"({TOTP}).click()")
    check('just signed in: no password asked for', b.wait("!!document.querySelector('.totp-key')", 10) and not b.js("!!document.querySelector('#confirm-password')"), b.text('body')[-400:])
    p.terminate(); p.wait(); p = start()
    b.load('/account')
    check('started again: still signed in', b.wait(f"!!({TOTP})", 10), b.js('location.href'))
    b.js(f"({TOTP}).click()")
    check('the password is asked for', b.wait("!!document.querySelector('#confirm-password')", 10) and not b.js("!!document.querySelector('.totp-key')"), b.text('body')[-400:])
    b.focus('#confirm-password'); b.type('not the password'); b.key('Enter')
    check('a wrong one: said, asked again', b.wait("(document.querySelector('.msg.bad') || {}).textContent", 10) == 'the password is wrong' and b.js("!!document.querySelector('#confirm-password')"), b.text('body')[-300:])
    b.js("[...document.querySelectorAll('button')].find(x => x.textContent === 'cancel').click()")
    check('cancelled: nothing set up, and it says so', b.wait("document.body.textContent.includes('the password was not given')", 5) and not b.js("!!document.querySelector('.totp-key')"), b.text('body')[-400:])
    b.js(f"({TOTP}).click()")
    b.wait("!!document.querySelector('#confirm-password')", 10)
    b.focus('#confirm-password'); b.type(pw); b.key('Enter')
    check('the right one: on it goes', b.wait("!!document.querySelector('.totp-key')", 10) and not b.js("!!document.querySelector('#confirm-password')"), b.text('body')[-400:])
    bad = [e for e in b.errors if ' 40' not in e and 'CONNECTION_REFUSED' not in e]
    check('no errors in the page', not bad, bad)
finally:
    p.terminate(); p.wait()
    b.close()
r = check.done()
if not r:
    shutil.rmtree(T)
sys.exit(r)
