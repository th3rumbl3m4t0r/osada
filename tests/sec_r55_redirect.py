"""Round 55: /signin?next= may only lead to this site (CVE-2012-2270, an open redirect after
signing in). A browser drops tabs and newlines from a URL, so "/<tab>/evil" is "//evil".

    tests/dropin-ui.sh target/release/osada sec_r55_redirect.py"""
import sys, time
sys.path.insert(0, __import__('os').path.dirname(__file__))
import cdp

BASE, NAME, PW = sys.argv[1], sys.argv[2], sys.argv[3]
cdp.BASE = BASE
check = cdp.Check()
b = cdp.Browser()
try:
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')", 10)
    b.focus('#si-name'); b.type(NAME); b.focus('#si-pw'); b.type(PW); b.key('Enter')
    check('signed in', b.wait("location.pathname === '/'", 10))
    for nxt in ['%2F%09%2Fevil.example%2Fx', '%2F%0A%2Fevil.example%2Fx', '%2F%0D%2Fevil.example%2Fx', '%2F%5C%2Fevil.example', '%2F%2Fevil.example',
                'https%3A%2F%2Fevil.example', 'javascript%3Aalert(1)', '%2F%09%5Cevil.example']:
        b.cmd('Page.navigate', True, url=BASE + '/signin?next=' + nxt)
        time.sleep(2.0)
        hist = b.cmd('Page.getNavigationHistory', True)
        urls = [e['url'] for e in hist['entries']]
        last = urls[-1]
        check(f'next={nxt}: stays on this site', 'evil.example' not in last and not last.startswith('javascript'), last)
    # and a next on this site still goes there, query and fragment kept
    b.cmd('Page.navigate', True, url=BASE + '/signin?next=' + '%2Fadmin%3Fx%3D1%23y')
    time.sleep(2.0)
    last = b.cmd('Page.getNavigationHistory', True)['entries'][-1]['url']
    check('next=/admin?x=1#y: goes there', last == BASE + '/admin?x=1#y', last)
finally:
    b.close()
sys.exit(check.done())
