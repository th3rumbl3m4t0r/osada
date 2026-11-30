"""Round 29 in headless Chromium, against a cluster where the first node and its edge share a
machine and the data is to go to nodes without public addresses:

- admin → nodes: one box a machine (the first node and its edge together), the table's second node
  of a machine marked, the map laid out without crossing lines;
- the map's "show": files, a storage group, only their nodes and those on the way;
- a module's tab (wiki) has a map of its own;
- admin → files: unticking storage on the node that keeps everything asks where it goes (the
  directory of / stays with the cluster log), moves the rest there, and node control saves.

    python3 -I tests/ui_r29.py <first-admin file> <https://name> <node name to move the data to> [--no-move]
"""
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

ADMIN, cdp.BASE, TO = sys.argv[1], sys.argv[2], sys.argv[3]
MOVE = "--no-move" not in sys.argv
check = cdp.Check()
pw = dict(l.split(": ", 1) for l in open(ADMIN).read().splitlines())["password"]
CY = "document.querySelector('%s .node-map-area')._cyreg.cy"
# crossings of the drawn lines (straight between the boxes' centres), and lines through a box
CROSS = """(sel => { const cy = document.querySelector(sel + ' .node-map-area')._cyreg.cy;
  const es = cy.edges().filter(e => e.data('kind') !== 'uplink').map(e => [e.source().position(), e.target().position(), e.source().id(), e.target().id()]);
  const side = (a, b, c) => (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
  let x = 0;
  for (let i = 0; i < es.length; i++) for (let j = i + 1; j < es.length; j++) {
    const [p1, p2, a, b] = es[i], [p3, p4, c, d] = es[j];
    if (a === c || a === d || b === c || b === d) continue;
    if (side(p3, p4, p1) * side(p3, p4, p2) < 0 && side(p1, p2, p3) * side(p1, p2, p4) < 0) x++;
  }
  let through = 0;
  for (const [p1, p2, a, b] of es) cy.nodes().forEach(n => { if (n.id() === a || n.id() === b) return;
    const bb = n.boundingBox(), steps = 40;
    for (let k = 1; k < steps; k++) { const t = k / steps, px = p1.x + (p2.x - p1.x) * t, py = p1.y + (p2.y - p1.y) * t;
      if (px > bb.x1 && px < bb.x2 && py > bb.y1 && py < bb.y2) { through++; break; } } });
  return [cy.nodes().length, es.length, x, through, cy.nodes().map(n => n.data('label').split('\\n')[0] + (n.data('onway') ? ' (on the way)' : ''))];
})('%s')"""

b = cdp.Browser()
try:
    b.load("/signin")
    b.wait("!!document.querySelector('#si-name')", 15)
    b.focus("#si-name"); b.type("admin"); b.focus("#si-pw"); b.type(pw); b.key("Enter")
    check("signed in", b.wait("!!document.querySelector('#nav a[href=\"/admin\"]')", 15))
    ov = b.js("fetch('/api/admin/overview', {credentials: 'same-origin'}).then(r => r.json()).then(v => JSON.stringify(v))")
    if isinstance(ov, str):
        ov = json.loads(ov)
    p = ov["placement"]
    name = {i: n.get("name") or i for i, n in p["nodes"].items()}
    first = ov["voter"]
    to = next(i for i, n in name.items() if n == TO)
    b.load("/admin/nodes")
    check("the map is drawn", b.wait("!!document.querySelector('#node-map canvas')", 20), b.text("#node-map"))
    time.sleep(2)
    m = b.js(CROSS % "#node-map")
    print("  map (all):", m)
    check("one box a machine (the first node and its edge as one)", m and m[0] == len(p["nodes"]) - 1, m)
    check("no crossing lines", m and m[2] == 0, m)
    check("no line through a box", m and m[3] == 0, m)
    lab = b.js(f"{CY % '#node-map'}.getElementById('{first}').data('label')")
    check("the machine's box names both nodes", lab and "+ " in lab, lab)
    check("the table marks the edge as the same machine", b.wait("[...document.querySelectorAll('table.grid tr.data')].some(r => r.textContent.includes('↳') && r.textContent.includes('with '))", 5))
    # show: files
    b.js("(() => { const s = document.querySelector('#map-focus'); s.value = 'files'; s.dispatchEvent(new Event('change')); })()")
    time.sleep(3)
    m = b.js(CROSS % "#node-map")
    print("  map (files):", m)
    check("files: a map of its nodes", m and m[0] >= 2, m)
    groups = list((p.get("storage_groups") or {}).keys())
    if groups:
        b.js(f"(() => {{ const s = document.querySelector('#map-focus'); s.value = 'group:{groups[0]}'; s.dispatchEvent(new Event('change')); }})()")
        time.sleep(3)
        m = b.js(CROSS % "#node-map")
        print(f"  map (group {groups[0]}):", m)
        members = [name[x] for x in p["storage_groups"][groups[0]]["nodes"]]
        check("the group's nodes, and those on the way, dashed", m and all(any(l.startswith(x) for l in m[4]) for x in members) and m[2] == 0, m)
    # a module's tab
    b.load("/admin/wiki")
    check("wiki: a map of where it is", b.wait("!!document.querySelector('#module-map canvas')", 20), b.text("#module-map"))
    time.sleep(2)
    print("  map (wiki tab):", b.js(CROSS % "#module-map"))
    # admin → files: storage off on the node that keeps everything
    b.load("/admin/files")
    check("files: the roles column says what storage is", b.wait("[...document.querySelectorAll('th')].some(t => t.textContent.includes('storage: all its data'))", 15))
    b.wait(f"!!document.querySelector('.mpick[data-for=\"node:{first}\"] input[data-value=\"store\"]')", 10)
    b.js(f"document.querySelector('.mpick[data-for=\"node:{first}\"] input[data-value=\"store\"]').click()")
    check("unticking storage asks where its data goes", b.wait("!!document.querySelector('#kept-dialog')", 5), b.text("body")[:300])
    t = b.text("#kept-dialog")
    print("  dialog:", t[:600].replace("\n", " | "))
    check("it says what the node keeps", "files (the cluster's default)" in t, t)
    check("it says the directory of / stays with the cluster log", "stays on" in t and "cluster log" in t, t)
    if MOVE:
        b.js(f"(() => {{ const s = document.querySelector('#kept-to'); s.value = '{to}'; s.dispatchEvent(new Event('change')); }})()")
        b.js("document.querySelector('#kept-move').click()")
        check("the save bar", b.wait("!!document.querySelector('.bar-save')", 5))
        b.js("document.querySelector('.bar-save button.primary').click()")
        check("node control saved", b.wait("(document.querySelector('#status') || {}).textContent.includes('node control saved')", 20), b.text("#status"))
        time.sleep(3)
        ov2 = b.js("fetch('/api/admin/overview', {credentials: 'same-origin'}).then(r => r.json()).then(v => JSON.stringify(v.placement))")
        p2 = json.loads(ov2) if isinstance(ov2, str) else ov2
        dfl = {k: name.get(v, v) for k, v in p2["defaults"].items()}
        print("  defaults now:", dfl)
        check("everything but the directory moved", all(v == TO for k, v in dfl.items() if k != "directory"), dfl)
        check("the directory of / stayed, with storage", dfl.get("directory") == name[first] and "store" in p2["nodes"][first]["roles"], dfl)
    else:
        b.js("[...document.querySelectorAll('.modal button')].find(x => x.textContent === 'cancel').click()")
    check("no page errors", not [e for e in b.errors if "401" not in e], b.errors)
finally:
    b.close()
sys.exit(check.done())
