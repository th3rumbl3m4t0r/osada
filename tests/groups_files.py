"""Round 26 (D-R4): files in a storage group, on three nodes (tests/groups-test.sh).

    python3 -I tests/groups_files.py http://<host:port> <admin> <password> <test folder>   (N3_PID set)
"""
import http.cookiejar, json, os, signal, sys, time, urllib.request

BASE, NAME, PW, D = sys.argv[1:5]
failed = []


def check(what, cond, detail=""):
    print(("PASS " if cond else "FAIL ") + what + (f"\n     {str(detail)[:600]}" if detail and not cond else ""), flush=True)
    if not cond:
        failed.append(what)


op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))


def a(method, path, body=None, raw=False):
    data = body if isinstance(body, bytes) else (None if body is None else json.dumps(body).encode())
    req = urllib.request.Request(BASE + path, method=method, data=data, headers={"x-shelf": "1", "content-type": "application/octet-stream" if isinstance(body, bytes) else "application/json"})
    try:
        with op.open(req, timeout=60) as r:
            b = r.read()
            return r.status, (b if raw else (json.loads(b) if b.strip() else None))
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode(errors="replace")


def wait(what, f, secs):
    end, last = time.time() + secs, None
    while time.time() < end:
        try:
            last = f()
            if last:
                return last
        except Exception as e:  # noqa: BLE001
            last = e
        time.sleep(1)
    print(f"     (waited {secs}s for {what}: {str(last)[:300]})")
    return False


s, _ = a("POST", "/api/signin", {"name": NAME, "password": PW})
check("the administrator signs in", s == 200, s)
big = os.urandom(5 * 1024 * 1024 + 12345)
small = b"hello group storage\n"
check("a small file", a("PUT", "/api/raw/home/a.txt", small)[0] in (200, 201, 204))
check("a folder", a("POST", "/api/mkdir", {"loc": "home", "path": "big"})[0] in (200, 201, 204))
check("a big file (5 MiB)", a("PUT", "/api/raw/home/big/b.bin", big)[0] in (200, 201, 204))

# node control: all three keep pieces; a group of them, 2 + 1
nodes = wait("three nodes", lambda: (lambda p: p if len(p["nodes"]) == 3 else None)(a("GET", "/api/admin/overview")[1]["placement"]), 60)
p = nodes
ids = {(n.get("name") or i): i for i, n in p["nodes"].items()}
check("home, n2, n3", set(ids) >= {"home", "n2", "n3"}, ids)
for i in p["nodes"].values():
    if "blob" not in i["roles"]:
        i["roles"].append("blob")
p["storage_groups"] = {"g3": {"data": 2, "parity": 1, "nodes": [ids["home"], ids["n2"], ids["n3"]]}}
s, v = a("POST", "/api/admin/placement", p)
check("node control: storage group g3 (2 + 1)", s == 200, (s, v))
check("all three linked", wait("links", lambda: all(ids[x] in (a("GET", "/api/admin/nodes/info")[1].get(ids["home"], {}).get("routes", {}).get("direct") or []) for x in ["n2", "n3"]), 60))
time.sleep(2)

s, v = a("POST", "/api/files/stores/move", {"owner": "u:admin", "to": "g3"})
check("move admin's home to g3", s == 200, (s, v))
seen_transfer = []


def moved():
    info = a("GET", "/api/admin/nodes/info")[1]
    for t in (info.get(ids["home"], {}) or {}).get("transfers") or []:
        if t["kind"] == "files-move":
            seen_transfer.append(t)
    r = a("GET", "/api/files/stores")[1]
    o = next(x for x in r["owners"] if x["owner"] == "u:admin")
    return o if (o.get("moving") or "").startswith(("done", "failed")) else None


o = wait("the move", moved, 120)
check("moved: done", o and o["moving"].startswith("done") and o["store"] == "g3", o)
check("the move was a transfer (admin → nodes)", any(t["what"].startswith("admin's home to storage group g3") for t in seen_transfer), seen_transfer[-1:] or "none")
check("its transfer finished with the whole size", any(t["finished"] and t["done"] >= len(big) for t in seen_transfer), seen_transfer[-1:])
s, b = a("GET", "/api/raw/home/big/b.bin", raw=True)
check("the big file reads back from the group", s == 200 and b == big, (s, len(b) if isinstance(b, bytes) else b))
s, b = a("GET", "/api/raw/home/a.txt", raw=True)
check("the small one too", s == 200 and b == small, (s, b))
s, l = a("GET", "/api/ls/home")
check("ls: a.txt and big", s == 200 and {"a.txt", "big"} <= {e["name"] for e in (l.get("entries") if isinstance(l, dict) else l) or []}, (s, l))
left = [os.path.join(r, f) for r, _, fs in os.walk(os.path.join(D, "home", "users", "admin")) for f in fs]
check("nothing left on home's disk", not left, left[:5])
pieces = {n: sum(len(fs) for _, _, fs in os.walk(os.path.join(D, n if n != "home" else "home/node", "pieces"))) for n in ["home", "n2", "n3"]}
check("pieces on all three nodes", all(v > 0 for v in pieces.values()), pieces)

# Round 66: two folders whose names differ only in case are two folders
for d in ("Docs", "docs", "Docs_x"):
    a("POST", "/api/mkdir", {"loc": "home", "path": d})
    a("PUT", f"/api/raw/home/{d}/in-{d}.txt", d.encode())
s, r = a("POST", "/api/mv", {"loc": "home", "moves": [{"from": "Docs", "to": "Moved"}]})
check("moving Docs leaves docs alone", s in (200, 204) and a("GET", "/api/raw/home/docs/in-docs.txt", raw=True)[:2] == (200, b"docs") and a("GET", "/api/raw/home/Moved/in-Docs.txt", raw=True)[:2] == (200, b"Docs"), (s, r))
a("POST", "/api/mkdir", {"loc": "home", "path": "DOCS"})
s, r = a("POST", "/api/rm", {"loc": "home", "paths": ["DOCS"]})
check("deleting DOCS leaves docs alone", a("GET", "/api/ls/home/DOCS")[0] == 404 and a("GET", "/api/raw/home/docs/in-docs.txt", raw=True)[:2] == (200, b"docs"), (s, r))

# pictures of a home kept in a group (Round 26 end): listed, dated by its name, a thumbnail made
import struct, zlib  # noqa: E401


def png(w, h):
    raw = b"".join(b"\x00" + b"".join(bytes([x * 4 % 256, y * 5 % 256, 128]) for x in range(w)) for y in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


a("POST", "/api/mkdir", {"loc": "home", "path": "photos"})
check("a picture into the home in g3", a("PUT", "/api/raw/home/photos/upload.png", png(640, 480))[0] in (200, 201, 204))
# a move starts the pictures' scan at once (an upload: within two minutes)
check("renamed (the scan starts)", a("POST", "/api/mv", {"loc": "home", "moves": [{"from": "photos/upload.png", "to": "photos/IMG_20240102_030405.png"}]})[0] in (200, 204))


last_pics = []


def listed():
    s, v = a("GET", "/api/pictures")
    last_pics[:] = [s, v]
    if s != 200 or v.get("scanning"):
        return None
    return v if any(it[1] == "IMG_20240102_030405.png" for it in v["items"]) else None


v = wait("the picture listed", listed, 60)
check("pictures: the picture of the home in g3 is listed", bool(v), last_pics)
it = next((x for x in (v or {"items": []})["items"] if x[1] == "IMG_20240102_030405.png"), None)
check("dated by its name (2024-01-02 03:04:05)", it and it[2] == 1704164645 and it[4] == "n", it)
s, t = a("GET", "/api/thumb/home/photos/IMG_20240102_030405.png", raw=True)
check("its thumbnail (a JPEG made from the group's pieces)", s == 200 and isinstance(t, bytes) and t[:2] == b"\xff\xd8", (s, t[:20] if isinstance(t, bytes) else t))

r = a("GET", "/api/files/stores")[1]
check("where: g3 keeps bytes on three nodes", len((r["groups"].get("g3") or {}).get("by_node") or {}) == 3, r["groups"])

# the pages: storage groups, where each home is kept, the move among the changes (headless Chromium)
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402
cdp.BASE = BASE
b = cdp.Browser()
try:
    b.load("/signin")
    b.wait("!!document.querySelector('#si-name')", 15)
    b.focus("#si-name"); b.type(NAME); b.focus("#si-pw"); b.type(PW); b.key("Enter")
    check("browser: signed in", b.wait("!!document.querySelector('#nav a[href=\"/admin\"]')", 15))
    b.load("/admin/files")
    check("files: storage groups lists g3, parity 2 + 1, usable", b.wait("(() => { const t = (document.querySelector('#storage-groups') || {}).textContent || ''; return t.includes('g3') && t.includes('parity: 2 + 1') && /any 1 node/.test(t) && /\\d (B|KB|MB|GB|TB)/.test(t); })()", 15), b.text('#storage-groups'))
    check("files: admin's home kept in storage group g3", b.wait("((document.querySelector('#homes-where') || {}).textContent || '').includes('storage group g3')", 15), b.text('#homes-where'))
    b.js("document.querySelector('#add-group').click()")
    check("a new group's card: the nodes, the preview", b.wait("!!document.querySelector('#group-preview')", 5))
    b.js("[...document.querySelectorAll('.modal input[type=checkbox][data-node]')].forEach(x => x.click())")
    check("three nodes picked: 2 + 1, any 1 may die", b.wait("/any 1 of them may die/.test(document.querySelector('#group-preview').textContent)", 5), b.text('#group-preview'))
    b.js("document.querySelector('#group-kind').value = 'mirror'; document.querySelector('#group-kind').dispatchEvent(new Event('change'))")
    check("as a mirror: any 2 may die, every node a whole copy", b.wait("/any 2 of them may die.*whole copy/.test(document.querySelector('#group-preview').textContent)", 5), b.text('#group-preview'))
    b.js("[...document.querySelectorAll('.modal button')].find(x => x.textContent === 'cancel').click()")
    b.load("/admin/nodes")
    check("nodes: the move among the changes, done", b.wait("(() => { const t = (document.querySelector('#transfers') || {}).textContent || ''; return t.includes(\"admin's home to storage group g3\") && t.includes('100 %'); })()", 15), b.text('#transfers'))
    check("browser: no page errors", not [e for e in b.errors if "401" not in e], b.errors)
finally:
    b.close()

# the catalog copied into the group: its note on every node; rebuilt from the pieces alone (no
# osada, no home): it names admin's files
import sqlite3, tempfile  # noqa: E401
s, v = a("POST", "/api/files/stores/copy-catalog", {"group": "g3"})
check("the catalog copied into the group", s == 200 and v.get("version"), (s, v))
dirs = {"home": os.path.join(D, "home", "node", "pieces"), "n2": os.path.join(D, "n2", "pieces"), "n3": os.path.join(D, "n3", "pieces")}
notes = {n: json.load(open(os.path.join(d, "meta", "catalog-g3.json"))) if os.path.exists(os.path.join(d, "meta", "catalog-g3.json")) else None for n, d in dirs.items()}
check("its note (the copy's manifest) on all three nodes", all(notes.values()) and len({json.dumps(x["manifest"], sort_keys=True) for x in notes.values()}) == 1, {k: bool(v) for k, v in notes.items()})
m = notes["n2"]["manifest"] if notes.get("n2") else None
byid = {ids[k]: d for k, d in dirs.items()}


def piece(pc):
    f = os.path.join(byid.get(pc["node"], "/nonexistent"), pc["h"][:2], pc["h"])
    return open(f, "rb").read() if os.path.exists(f) else None


# sealed at rest (D7): no piece holds the catalog's SQLite header in the clear
plain = [pc["h"] for st in (m or {"stripes": []})["stripes"] for pc in st["pieces"] if (piece(pc) or b"").find(b"SQLite format 3") >= 0]
check("the catalog's pieces are sealed (no SQLite header in any)", m and not plain, plain)
import subprocess  # noqa: E401
try:
    note = os.path.join(dirs["n2"], "meta", "catalog-g3.json")
    tmp = tempfile.mktemp(suffix=".db")
    r = subprocess.run([os.environ["OSADA_BIN"], "pieces-open", "--manifest", note, "--key", os.path.join(D, "home", "secret.key"), "--pieces", ",".join(dirs.values()), "--out", tmp], capture_output=True, text=True)
    rows = {r[0] for r in sqlite3.connect(tmp).execute("SELECT path FROM entries WHERE root = 'u:admin'")} if r.returncode == 0 else r.stderr
    nokey = subprocess.run([os.environ["OSADA_BIN"], "pieces-open", "--manifest", note, "--pieces", ",".join(dirs.values()), "--out", tmp + ".x"], capture_output=True, text=True)
    os.unlink(tmp)
except Exception as e:  # noqa: BLE001
    rows, nokey = str(e), None
check("osada pieces-open: the catalog rebuilt from the pieces and secret.key names /big/b.bin and /a.txt", isinstance(rows, set) and {"/big/b.bin", "/a.txt"} <= rows, rows)
check("without secret.key it cannot", nokey is not None and nokey.returncode != 0 and "secret.key" in nokey.stderr, nokey and nokey.stderr)

# n3 dies: read and write all the same
os.kill(int(os.environ["N3_PID"]), signal.SIGKILL)
time.sleep(2)
s, b = a("GET", "/api/raw/home/big/b.bin", raw=True)
check("n3 gone: the big file reads (rebuilt from parity)", s == 200 and b == big, (s, len(b) if isinstance(b, bytes) else b))
c = os.urandom(3 * 1024 * 1024)
check("n3 gone: a new file written (on the two left)", a("PUT", "/api/raw/home/c.bin", c)[0] in (200, 201, 204))
s, b = a("GET", "/api/raw/home/c.bin", raw=True)
check("and read", s == 200 and b == c)
check("rename a folder", a("POST", "/api/mv", {"loc": "home", "moves": [{"from": "big", "to": "big2"}]})[0] in (200, 204), a("GET", "/api/ls/home"))
s, b = a("GET", "/api/raw/home/big2/b.bin", raw=True)
check("read under its new name", s == 200 and b == big, s)
check("remove a file", a("POST", "/api/rm", {"loc": "home", "paths": ["a.txt"]})[0] in (200, 204) or a("POST", "/api/rm", {"loc": "home", "path": "a.txt"})[0] in (200, 204))
check("gone", a("GET", "/api/raw/home/a.txt", raw=True)[0] == 404)

# n3 back: what it missed (c.bin's pieces) is rebuilt onto it
import shlex, subprocess  # noqa: E401
n3 = subprocess.Popen(shlex.split(os.environ["N3_CMD"]), stdout=open(os.path.join(D, "n3-again.log"), "w"), stderr=subprocess.STDOUT)
try:
    check("n3 back", wait("n3's link", lambda: ids["n3"] in (a("GET", "/api/admin/nodes/info")[1].get(ids["home"], {}).get("routes", {}).get("direct") or []), 60))
    before = (a("GET", "/api/files/stores")[1]["groups"]["g3"]["by_node"] or {}).get(ids["n3"], 0)
    s, v = a("POST", "/api/files/stores/check", {"group": "g3"})
    check("checked now: a file repaired", s == 200 and v["result"].startswith("1 files repaired"), (s, v))
    after = (a("GET", "/api/files/stores")[1]["groups"]["g3"]["by_node"] or {}).get(ids["n3"], 0)
    check("n3 keeps more now (c.bin's pieces)", after > before, (before, after))
    info = a("GET", "/api/admin/nodes/info")[1]
    check("the repair was a transfer", any(t["kind"] == "group-repair" and t["finished"] for t in (info.get(ids["home"], {}) or {}).get("transfers") or []))
    s, v = a("POST", "/api/files/stores/check", {"group": "g3"})
    check("checked again: nothing to do", s == 200 and v["result"].startswith("0 files repaired"), (s, v))
finally:
    n3.kill()
    n3.wait()

# back to home's disk (with n3 down again: the two left are enough)
s, v = a("POST", "/api/files/stores/move", {"owner": "u:admin", "to": "local"})
check("move it back to home's disk", s == 200, (s, v))
o = wait("the move back", lambda: (lambda o: o if (o.get("moving") or "").startswith(("done", "failed")) else None)(next(x for x in a("GET", "/api/files/stores")[1]["owners"] if x["owner"] == "u:admin")), 120)
check("moved back: done", o and o["moving"].startswith("done") and not o["store"], o)
check("on home's disk again", open(os.path.join(D, "home", "users", "admin", "big2", "b.bin"), "rb").read() == big)
s, b = a("GET", "/api/raw/home/c.bin", raw=True)
check("the file written while n3 was down came back too", s == 200 and b == c, s)
print("FAILED: " + ", ".join(failed) if failed else "all ok")
sys.exit(1 if failed else 0)
