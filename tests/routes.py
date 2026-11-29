"""Round 26 (D-R1, D-R2): routes through nodes and the painter, on four nodes (tests/routes-test.sh).

    python3 -I tests/routes.py <data dir of home> <http://127.0.0.1:port>   (GW1_PID in the environment)
"""
import json
import os
import signal
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

D, cdp.BASE = sys.argv[1], sys.argv[2]
check = cdp.Check()
pw = dict(l.split(": ", 1) for l in open(D + "/first-admin").read().splitlines())["password"]
b = cdp.Browser()


def api(method, path, body=None):
    js = (f"fetch({json.dumps(path)}, {{method: {json.dumps(method)}, headers: {{'content-type': 'application/json', 'x-shelf': '1'}}"
          + (f", body: JSON.stringify({json.dumps(body)})" if body is not None else "")
          + "}).then(async r => ({status: r.status, body: await r.text()}))")
    r = b.js(js)
    try:
        r['json'] = json.loads(r['body'])
    except Exception:
        r['json'] = None
    return r


def info():
    return api('GET', '/api/admin/nodes/info')['json'] or {}


def wait_for(what, f, secs):
    end = time.time() + secs
    last = None
    while time.time() < end:
        try:
            last = f()
            if last:
                return last
        except Exception as e:  # noqa: BLE001
            last = e
        time.sleep(1)
    print(f"  (waited {secs}s for {what}; last: {str(last)[:300]})")
    return False


try:
    b.load("/")
    b.wait("!!document.querySelector('#si-name')")
    b.focus("#si-name"); b.type("admin"); b.focus("#si-pw"); b.type(pw); b.key("Enter")
    check("signed in", b.wait("!!document.querySelector('#nav a[href=\"/admin\"]')", 10))
    ov = api('GET', '/api/admin/overview')['json']
    p = ov['placement']
    ids = {}
    for i, n in p['nodes'].items():
        ids[n.get('name') or i] = i
    check("four nodes", all(x in ids for x in ['home', 'gw1', 'gw2', 'branch']), ids)
    home, gw1, gw2, br = ids['home'], ids['gw1'], ids['gw2'], ids['branch']
    # the gateways' links learnt (they dialed home), so branch can go through them
    check("gateways linked to home", wait_for("gateways", lambda: all(gw in (info().get(home, {}).get('routes', {}).get('direct') or []) for gw in [gw1, gw2]), 40))

    # node control: branch has no default route; gw1 first, gw2 the failover
    p['nodes'][br]['no_default_route'] = True
    p['nodes'][br]['uplinks'] = [gw1, gw2]
    r = api('POST', '/api/admin/placement', p)
    check("node control saved", r['status'] == 200, r)

    def through(src, dst, hop):
        i = info().get(src, {})
        for x in (i.get('routes') or {}).get('paths') or []:
            if x['to'] == dst and x['hops'] == [hop, dst]:
                return i
        return None
    check("home reaches branch through gw1", wait_for("home → gw1 → branch", lambda: through(home, br, gw1), 60))
    i = wait_for("branch through gw1, no direct link to home", lambda: (lambda x: x if x and home not in ((x.get('routes') or {}).get('direct') or []) else None)(through(br, home, gw1)), 60)
    check("branch answers (its facts came through gw1), its direct link to home closed", i, i and i.get('routes'))
    check("branch has a routed link to home", i and home in ((i.get('routes') or {}).get('routed') or {}), i and i.get('routes'))
    g = info().get(gw1, {})
    check("gw1 passes packets on for others", (g.get('routes') or {}).get('forwarded', 0) > 0, g.get('routes'))

    # bulk traffic its own way (Round 26's end): branch's bulk uplink gw2, the rest still through gw1
    p = api('GET', '/api/admin/overview')['json']['placement']
    p['nodes'][br]['bulk_uplinks'] = [gw2]
    r = api('POST', '/api/admin/placement', p)
    check("node control: branch's bulk through gw2", r['status'] == 200, r)

    def bulk_through(src, dst, hop):
        i = info().get(src, {})
        return i if any(x['to'] == dst and x['hops'] == [hop, dst] for x in (i.get('routes') or {}).get('bulk_paths') or []) else None
    check("home's bulk to branch through gw2", wait_for("home bulk → gw2 → branch", lambda: bulk_through(home, br, gw2), 60), info().get(home, {}).get('routes'))
    check("branch's bulk to home through gw2", wait_for("branch bulk → gw2", lambda: bulk_through(br, home, gw2), 60))
    check("the rest still through gw1", through(br, home, gw1), info().get(br, {}).get('routes'))

    # gw1 goes away: gw2 carries it
    os.kill(int(os.environ['GW1_PID']), signal.SIGKILL)
    i = wait_for("branch through gw2", lambda: through(br, home, gw2), 90)
    check("after gw1 died, branch answers through gw2", i, i and i.get('routes'))
    check("home reaches branch through gw2", wait_for("home → gw2 → branch", lambda: through(home, br, gw2), 60))

    # the painter: right-click branch on the map → uplinks → gw2 → first; save
    b.load("/admin/nodes")
    check("the map is drawn", b.wait("!!(window.__nodeMap && window.__nodeMap.nodes().length === 4)", 20), b.text('#node-map'))

    def right_click(expr):
        b.js("window.__nodeMap.container().scrollIntoView({block: 'center'})")
        time.sleep(0.3)
        x, y = b.js(f"(() => {{ const g = window.__nodeMap, e = {expr}; const p = e.isNode() ? e.renderedPosition() : e.renderedMidpoint(); const r = g.container().getBoundingClientRect(); return [r.left + p.x, r.top + p.y]; }})()")
        for t in ('mouseMoved', 'mousePressed', 'mouseReleased'):
            b.cmd('Input.dispatchMouseEvent', True, type=t, x=x, y=y, button='right', buttons=2 if t == 'mousePressed' else 0, clickCount=1)
        return b.wait("!!document.querySelector('.ctxmenu')", 5)

    def pick(label_start):
        ok = b.js(f"(() => {{ const ms = [...document.querySelectorAll('.ctxmenu')]; const m = ms[ms.length - 1]; const it = [...m.querySelectorAll('.item')].find(x => x.dataset.label.startsWith({json.dumps(label_start)})); if (!it) return false; it.click(); return true; }})()")
        time.sleep(0.2)
        return ok

    b.js("(() => { const g = window.__nodeMap; g.fit(); })()")
    time.sleep(0.5)
    check("a node's menu", right_click(f"g.getElementById({json.dumps(br)})"), b.text('body')[:200])
    check("its menu: modules, uplinks, no default route", all(b.js(f"[...document.querySelectorAll('.ctxmenu .item')].some(x => x.dataset.label.startsWith({json.dumps(s)}))") for s in ['modules', 'uplinks', 'no default route']))
    check("no default route is ticked", b.js("[...document.querySelectorAll('.ctxmenu .item')].find(x => x.dataset.label.startsWith('no default route')).querySelector('.tick').textContent === '✓'"))
    ok = pick('uplinks') and pick('gw2') and pick('first')
    check("uplinks → gw2 → first", ok)
    check("the save bar", b.wait("[...document.querySelectorAll('.bar-save button')].some(x => x.textContent === 'save')", 5))
    check("the map shows gw2 as the uplink", b.wait(f"(() => {{ const e = window.__nodeMap.getElementById('up:{br}>{gw2}'); return e && e.length && e.data('rank') === 0; }})()", 5))
    # a link's menu: home ↔ gw2 as a backup
    a, z = sorted([home, gw2])
    check("a link's menu", right_click(f"g.getElementById('{a}~{z}')"), b.js("window.__nodeMap.edges().map(e => e.id()).join(' ')"))
    check("backup", pick('backup'))
    # a module from the menu: web on gw2 (it had none: on), chat (it had it with store: off)
    check("gw2's menu", right_click(f"g.getElementById({json.dumps(gw2)})"))
    check("modules → web", pick('modules') and pick('web'))
    check("gw2's menu again", right_click(f"g.getElementById({json.dumps(gw2)})"))
    check("chat is ticked (store)", pick('modules') and b.js("[...document.querySelectorAll('.ctxmenu')].pop().querySelector('.item[data-label=\"chat\"] .tick').textContent === '✓'"))
    check("chat off", pick('chat'))
    b.js("[...document.querySelectorAll('.bar-save button')].find(x => x.textContent === 'save').click()")
    time.sleep(1.5)
    p2 = api('GET', '/api/admin/overview')['json']['placement']
    check("saved: branch's uplinks gw2 then gw1", p2['nodes'][br].get('uplinks') == [gw2, gw1], p2['nodes'][br])
    check("saved: home ↔ gw2 backup", any(r['use'] == 'backup' and {r['a'], r['b']} == {home, gw2} for r in p2.get('link_rules', [])), p2.get('link_rules'))
    check("saved: web on gw2 (edge-http), chat off (never)", 'edge-http' in p2['nodes'][gw2]['roles'] and p2['nodes'][gw2]['rules'].get('chat') == 'never', p2['nodes'][gw2])
    check("nothing left to save", b.wait("!document.querySelector('.bar-save')", 5))
    check("no page errors", not [e for e in b.errors if "401" not in e], b.errors)
finally:
    b.close()
sys.exit(check.done())
