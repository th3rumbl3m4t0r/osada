"""Chat on a phone: nothing is wider than the screen, whatever is written, in both looks. A room with
what makes a page wide: a long answer (the room list shows it on one line), a Markdown table, code, a
long address, a long word, a file with a long name. One pane at a time, a way back to the rooms, the
box to write in on the screen.

    tests/dropin-ui.sh target/release/osada ui_chat_phone.py [folder for screenshots]
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

cdp.BASE = sys.argv[1]
USER, PW = sys.argv[2], sys.argv[3]
SHOTS = sys.argv[5] if len(sys.argv) > 5 else None
check = cdp.Check()
TEXTS = [
    'short',
    'Ransomware shows up in the feeds every month since September, most of it in October, and it dropped off '
    'sharply in November; most of the stories are from The Register and from BleepingComputer. ' * 3,
    '**Ransomware by month**\n\n| Month | Stories | What was written about most in that month | Source |\n|---|---|---|---|\n'
    '| September 2026 | 18 | hospitals, a school district and two makers of car parts | The Register Security |\n'
    '| October 2026 | 22 | the ARTEX framework | BleepingComputer |\n\n1. **First**: `systemctl status agent.service`\n2. *Second*',
    '```\n2026-12-26 09:39:57 apptab systemd[1]: Starting newsagent-fetch.service - News agent - RSS feed fetcher, every 30 minutes\n```',
    'https://www.theregister.com/security/2026/12/22/ivanti-down-and-out-pulls-it-service-management-cloud-offline-after-ai-powered-attack/5318108?at_medium=RSS',
    'x' * 300,
]


def shot(b, name):
    if SHOTS:
        b.screenshot(os.path.join(SHOTS, name + '.png'))


WIDE = """(() => {
  const w = document.documentElement.clientWidth, out = [];
  const de = document.scrollingElement;
  if (de.scrollWidth > w) out.push('page ' + de.scrollWidth + ' > ' + w);
  for (const e of document.querySelectorAll('main, main *')) {
    const r = e.getBoundingClientRect();
    if (r.width && r.right > w + 1 && !e.closest('.last, .n')) out.push((e.id || e.className || e.tagName) + ' ' + Math.round(r.right));
    if (['auto', 'scroll'].includes(getComputedStyle(e).overflowX) && e.scrollWidth > e.clientWidth + 1) out.push('scrolls: ' + (e.id || e.className || e.tagName));
  }
  return out.slice(0, 6).join('; ');
})()"""

b = cdp.Browser()
try:
    b.cmd('Emulation.setFocusEmulationEnabled', True, enabled=True)
    b.load('/signin')
    b.wait("!!document.querySelector('#si-name')")
    b.focus('#si-name')
    b.type(USER)
    b.focus('#si-pw')
    b.type(PW)
    b.key('Enter')
    check('signs in', b.wait("location.pathname !== '/signin' && !!document.querySelector('#who a.navlink')", 15), b.js('location.href'))
    # the page's own calls are in a module: the same, for this test
    b.js("""window.api = (method, url, body) => fetch(url, { method, headers: { 'x-shelf': '1', 'content-type': 'application/json' },
        body: JSON.stringify(body) }).then(async r => { if (!r.ok) throw new Error(url + ' ' + r.status + ' ' + await r.text()); return r.json().catch(() => ({})); }), 1""")
    room = b.js("api('POST', '/api/chat/rooms', { name: 'a room with quite a long name for a phone', members: [] }).then(d => d.id)")
    for t in TEXTS:
        b.js(f"api('POST', '/api/chat/rooms/{room}/do', {{ op: 'say', text: {json.dumps(t)} }}).then(() => 1)")
    b.js(f"""(() => {{ const f = new FormData(); return fetch('/api/chat/rooms/{room}/file?name=' + 'a-very-long-file-name-'.repeat(6) + '.txt',
        {{ method: 'POST', headers: {{ 'x-shelf': '1' }}, body: 'hello' }}).then(r => r.status); }})()""")
    for look in ('x11', 'modern'):
        b.js(f"""fetch('/api/me/prefs', {{ method: 'PUT', headers: {{ 'x-shelf': '1', 'content-type': 'application/json' }},
            body: JSON.stringify({{ name: 'skin', value: '{look}' }}) }}).then(r => r.status)""")
        for w, height in ((360, 740), (412, 915), (320, 568)):
            b.cmd('Emulation.setDeviceMetricsOverride', True, width=w, height=height, deviceScaleFactor=2, mobile=True)
            b.load('/chat')
            b.wait(f"!!document.querySelector('.chat-room-item') && document.documentElement.classList.contains('skin-{look}')")
            b.js("new Promise(r => setTimeout(r, 400))")
            wide = b.js(WIDE)
            check(f'{look} {w}: the rooms fit', not wide, wide)
            shot(b, f'{look}-{w}-rooms')
            b.js("document.querySelector('.chat-room-item').click()")
            b.wait("document.querySelectorAll('.chat-msg').length >= 6")
            wide = b.js(WIDE)
            check(f'{look} {w}: the room fits', not wide, wide)
            box = b.js("(() => { const r = document.querySelector('#chat-compose').getBoundingClientRect(); return [Math.round(r.top), Math.round(r.bottom), innerHeight, Math.round(document.querySelector('#chat-log').clientHeight)]; })()")
            check(f'{look} {w}: the box to write in is on the screen', 0 <= box[0] and box[1] <= box[2], str(box))
            shot(b, f'{look}-{w}-room')
            vis = "(e => !!e && e.getBoundingClientRect().width > 0)(document.querySelector('%s'))"
            check(f'{look} {w}: only the room is there, the messages have a good part of the screen',
                  not b.js(vis % '.chat-side') and box[3] >= height * 0.35, str(box))
            check(f'{look} {w}: no keyboard over it', b.js("document.activeElement.id !== 'chat-compose'"))
            b.js("document.querySelector('#chat-title .chat-back').click()")
            check(f'{look} {w}: the way back to the rooms', b.wait("location.pathname + location.search === '/chat' && " + vis % '.chat-side' + ' && !' + vis % '.chat-pane'),
                  b.js("location.href + ' ' + document.querySelector('.chat').className"))
    b.cmd('Emulation.setDeviceMetricsOverride', True, width=1280, height=900, deviceScaleFactor=1, mobile=False)
    b.load(f'/chat?room={room}')
    b.wait("document.querySelectorAll('.chat-msg').length >= 6")
    check('a big screen: the rooms and the room side by side, no way back needed', b.js("""(() => { const w = q => document.querySelector(q).getBoundingClientRect();
        return w('.chat-side').width >= 200 && w('.chat-pane').left > w('.chat-side').right && w('.chat-pane').width > 600 && w('.chat-back').width === 0; })()"""))
    wide = b.js(WIDE)
    check('a big screen: fits', not wide, wide)
    errors = [e for e in b.errors if '/api/account' not in str(e)]      # asked before the sign-in: 401
    check('no page errors', not errors, errors)
finally:
    b.close()
sys.exit(check.done())
