"""Round 26's end (D-R5) on localhost: the files service on three nodes behind an edge. A drop-in
home and n2, n3 (files, idp: they keep the root OU's secrets), an edge e1. A storage group g3 of the
three (2 + 1) keeps admin's home; alice's stays on home's disk. Then:

- one files node: nothing changes (no x-osada-seq);
- node control: the files service on home, n2, n3, round robin: n2 and n3 get the databases;
- reads through the edge spread over the three (x-osada-node), writes go to the leader, a read
  right after a write sees it (read-your-writes), alice's home is read on n2/n3 from home's disk
  (also a range);
- home killed: n2 takes over within seconds; admin signs in again, reads and writes in g3;
  alice's home is unavailable (its disk is gone), not wrong;
- home back: it follows n2 and takes its databases (a snapshot), the file written meanwhile is
  there, alice's home is back;
- "make leader": home leads again, nothing lost.

    python3 -I tests/spread.py [<the osada binary>]       (as root; /root/t-spread, removed after)
"""
import json, os, re, shutil, signal, subprocess, sys, time

B = os.path.realpath(sys.argv[1] if len(sys.argv) > 1 else "target/release/osada")
D = "/root/t-spread"
HOME_LINK, HOME_HTTP = 18950, 18951
N_LINK = {"n2": 18952, "n3": 18953}
E_LINK, HTTPS = 18960, 18961
HOST = "spread.example"
failed = []


def check(what, cond, detail=""):
    print(("PASS " if cond else "FAIL ") + what + (f"\n     {str(detail)[:700]}" if detail and not cond else ""), flush=True)
    if not cond:
        failed.append(what)


def curl(url, *args, data=None):
    """status, headers (lower case), body (bytes)"""
    cmd = ["curl", "-sk", "-D", "-", "--max-time", "60", "--resolve", f"{HOST}:{HTTPS}:127.0.0.1"] + list(args)
    if data is not None:
        cmd += ["--data-binary", "@-"]
    out = subprocess.run(cmd + [url], capture_output=True, input=data).stdout
    head, _, body = out.partition(b"\r\n\r\n")
    while head.startswith(b"HTTP/") and body.startswith(b"HTTP/"):
        head, _, body = body.partition(b"\r\n\r\n")
    lines = head.decode(errors="replace").split("\r\n")
    status = int(lines[0].split()[1]) if lines and lines[0].startswith("HTTP") else 0
    return status, {l.split(":", 1)[0].lower(): l.split(":", 1)[1].strip() for l in lines[1:] if ":" in l}, body


def wait_for(what, f, secs=90):
    end, last = time.time() + secs, None
    while time.time() < end:
        try:
            last = f()
            if last:
                return last
        except Exception as e:  # noqa: BLE001
            last = e
        time.sleep(0.5)
    check(f"waiting for {what}", False, last)
    return None


E = f"https://{HOST}:{HTTPS}"
HB = f"http://127.0.0.1:{HOME_HTTP}"


class Who:
    """A signed-in visitor of the edge (or home's LAN listener)."""

    def __init__(self, base=E):
        self.base, self.cookie = base, None

    def sign_in(self, name, pw):
        s, h, b = curl(self.base + "/api/signin", "-X", "POST", "-H", "x-shelf: 1", "-H", "content-type: application/json", data=json.dumps({"name": name, "password": pw}).encode())
        c = h.get("set-cookie", "").split(";")[0]
        self.cookie = c or self.cookie
        return s, b

    def req(self, method, path, body=None, *extra):
        args = ["-X", method, "-H", "x-shelf: 1"] + (["-H", f"cookie: {self.cookie}"] if self.cookie else []) + list(extra)
        if body is not None and not isinstance(body, bytes):
            body = json.dumps(body).encode()
            args += ["-H", "content-type: application/json"]
        return curl(self.base + path, *args, data=body)

    def json(self, method, path, body=None):
        s, h, b = self.req(method, path, body)
        try:
            return s, json.loads(b) if b.strip() else None
        except ValueError:
            return s, b.decode(errors="replace")


procs, logs = {}, {}
henv = dict(os.environ, OSADA_DATA=f"{D}/home", OSADA_BIND=f"127.0.0.1:{HOME_HTTP}", OSADA_LINK_BIND=f"127.0.0.1:{HOME_LINK}", OSADA_NODE="home")


def start(name):
    logs[name] = open(f"{D}/{name}.log", "a")
    if name == "home":
        procs[name] = subprocess.Popen([B, "serve"], env=henv, stdout=logs[name], stderr=subprocess.STDOUT)
    elif name == "e1":
        procs[name] = subprocess.Popen([B, "serve", "--data", f"{D}/e1", "--listen", f"127.0.0.1:{E_LINK}", "--relay", f"127.0.0.1:{HTTPS}", "--peer", f"home@127.0.0.1:{HOME_LINK}"],
                                       stdout=logs[name], stderr=subprocess.STDOUT, env=dict(os.environ, RUST_LOG="info"))
    else:
        procs[name] = subprocess.Popen([B, "serve", "--data", f"{D}/{name}", "--listen", f"127.0.0.1:{N_LINK[name]}", "--peer", f"home@127.0.0.1:{HOME_LINK}"],
                                       stdout=logs[name], stderr=subprocess.STDOUT, env=dict(os.environ, RUST_LOG="info"))


def log(name):
    return open(f"{D}/{name}.log", errors="replace").read()


shutil.rmtree(D, ignore_errors=True)
os.makedirs(f"{D}/home")
try:
    start("home")
    wait_for("home's first administrator", lambda: os.path.exists(f"{D}/home/node/first-admin"))
    pw = open(f"{D}/home/node/first-admin").read().split("password:")[1].strip()
    lan = Who(HB)
    check("admin signs in at home", lan.sign_in("admin", pw)[0] == 200)
    for n, roles in [("n2", "idp,store,blob"), ("n3", "idp,store,blob"), ("e1", "edge-http")]:
        tok = subprocess.run([B, "token", "--data", f"{D}/home/node", "--node", n, "--roles", roles], capture_output=True, text=True).stdout.strip()
        j = subprocess.run([B, "join", "--data", f"{D}/{n}", "--node", n, "--token", tok, "--peer", f"127.0.0.1:{HOME_LINK}"], capture_output=True, text=True)
        check(f"{n} joined", "joined the cluster" in j.stdout, j.stdout + j.stderr)
    os.makedirs(f"{D}/e1/edge-tls")
    subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout", f"{D}/e1/edge-tls/privkey.pem",
                    "-out", f"{D}/e1/edge-tls/fullchain.pem", "-days", "2", "-subj", f"/CN={HOST}", "-addext", f"subjectAltName=DNS:{HOST}"], check=True, capture_output=True)
    for n in ["n2", "n3", "e1"]:
        start(n)
    p = wait_for("four nodes", lambda: (lambda p: p if len(p["nodes"]) == 4 else None)(lan.json("GET", "/api/admin/overview")[1]["placement"]), 60)
    ids = {(n.get("name") or i): i for i, n in p["nodes"].items()}
    rid = {v: k for k, v in ids.items()}
    check("home, n2, n3, e1", set(ids) >= {"home", "n2", "n3", "e1"}, ids)
    # the root OU's secrets on n2 and n3 as well (sign-in there when home is gone, D-U45); g3
    p["default_secrets"] = sorted(set(p["default_secrets"]) | {ids["n2"], ids["n3"]})
    # their addresses: every node links to every other (the mesh), not only through home
    for n, port in [("n2", N_LINK["n2"]), ("n3", N_LINK["n3"]), ("e1", E_LINK)]:
        p["nodes"][ids[n]]["link"] = f"127.0.0.1:{port}"
    p["storage_groups"] = {"g3": {"data": 2, "parity": 1, "nodes": [ids["home"], ids["n2"], ids["n3"]]}}
    s, v = lan.json("POST", "/api/admin/placement", p)
    check("node control: secrets on n2, n3; storage group g3; the nodes' addresses", s == 200, v)
    def mesh():
        info = lan.json("GET", "/api/admin/nodes/info")[1]
        return all(set(ids[x] for x in ["home", "n2", "n3", "e1"] if x != me) <= set((info.get(ids[me], {}).get("routes", {}) or {}).get("direct") or []) for me in ["n2", "n3"])
    check("n2 and n3 linked to every node directly", bool(wait_for("the mesh", mesh, 90)), lan.json("GET", "/api/admin/nodes/info")[1].get(ids["n2"], {}).get("routes"))
    wait_for("the edge answering", lambda: curl(E + "/")[0] == 200)
    ed = Who()
    s, b = ed.sign_in("admin", pw)
    check("admin signs in through the edge", s == 200, b[:200])
    s, v = ed.json("POST", "/api/admin/users", {"name": "alice", "display": "Alice", "ou": 1, "password": "alice-pass-123456"})
    check("alice made", s == 200, v)
    # one files node: as ever
    s, h, _ = ed.req("GET", "/api/ls/home")
    check("one files node: answered, no x-osada-seq", s == 200 and "x-osada-seq" not in h, (s, h))
    small = b"kept in g3\n" * 50
    check("a file in admin's home", ed.req("PUT", "/api/raw/home/g.txt", small)[0] in (200, 201, 204))
    s, v = ed.json("POST", "/api/files/stores/move", {"owner": "u:admin", "to": "g3"})
    check("admin's home to g3", s == 200, v)
    wait_for("the move done", lambda: (lambda o: (o.get("moving") or "").startswith("done"))(next(x for x in ed.json("GET", "/api/files/stores")[1]["owners"] if x["owner"] == "u:admin")), 120)
    al = Who()
    wait_for("alice signing in", lambda: al.sign_in("alice", "alice-pass-123456")[0] == 200, 60)
    big = os.urandom(3 * 1024 * 1024 + 777)
    check("a file in alice's home (home's disk)", al.req("PUT", "/api/raw/home/pic.bin", big)[0] in (200, 201, 204))

    # the files service on three nodes, round robin
    p = ed.json("GET", "/api/admin/overview")[1]["placement"]
    p["files_service"] = {"mode": "round-robin", "nodes": [ids["home"], ids["n2"], ids["n3"]], "every_ms": 1000, "fails": 3, "passes": 2}
    s, v = ed.json("POST", "/api/admin/placement", p)
    check("node control: the files service on home, n2, n3, round robin", s == 200, v)

    def synced():
        s, v = ed.json("GET", "/api/files/service")
        if s != 200 or not isinstance(v, dict):
            return None
        ok = [n for n in v.get("nodes", []) if n.get("up") and n.get("synced") and n.get("role") in ("leader", "replica")]
        return v if len(ok) == 3 else None
    st = wait_for("n2 and n3 with the databases", synced, 90)
    check("home leads, n2 and n3 replicas", st and rid.get(st["leader"]) == "home" and sorted(rid[n["node"]] + ":" + n["role"] for n in st["nodes"]) == ["home:leader", "n2:replica", "n3:replica"], st)
    check("n2 got a snapshot", "the databases copied from" in log("n2"), log("n2")[-1500:])
    time.sleep(3)  # the edge sees them healthy

    # reads spread, writes to the leader
    served = {}
    for i in range(12):
        s, h, b = ed.req("GET", "/api/raw/home/g.txt")
        if s == 200 and b == small:
            served[rid.get(h.get("x-osada-node"), "?")] = served.get(rid.get(h.get("x-osada-node"), "?"), 0) + 1
    check("reads spread over home, n2, n3 (round robin)", set(served) == {"home", "n2", "n3"}, served)
    s, h, _ = ed.req("PUT", "/api/raw/home/w0.txt", b"to the leader")
    check("a write goes to the leader", s in (200, 201, 204) and rid.get(h.get("x-osada-node")) == "home" and h.get("x-osada-seq"), (s, h))
    bad = []
    for i in range(10):
        body = f"read your writes {i}\n".encode()
        s1, _, _ = ed.req("PUT", f"/api/raw/home/ryw-{i}.txt", body)
        s2, h2, b2 = ed.req("GET", f"/api/raw/home/ryw-{i}.txt")
        if s1 not in (200, 201, 204) or s2 != 200 or b2 != body:
            bad.append((i, s1, s2, h2.get("x-osada-node"), b2[:60]))
    check("a read right after a write sees it (10 times, any node)", not bad, bad)
    s, v = ed.json("GET", "/api/ls/home")
    check("the listing has them", s == 200 and {f"ryw-{i}.txt" for i in range(10)} <= {e["name"] for e in v.get("entries", v if isinstance(v, list) else [])}, str(v)[:300])
    got = {}
    for i in range(9):
        s, h, b = al.req("GET", "/api/raw/home/pic.bin")
        got[rid.get(h.get("x-osada-node"), "?")] = (s, b == big)
    check("alice's home (home's disk) read from n2 and n3 too", {"n2", "n3"} <= set(got) and all(v == (200, True) for v in got.values()), got)
    rng = {}
    for i in range(6):
        s, h, b = al.req("GET", "/api/raw/home/pic.bin", None, "-H", "range: bytes=1000000-1000099")
        rng[rid.get(h.get("x-osada-node"), "?")] = (s, b == big[1000000:1000100])
    check("... and a range of it", all(v == (206, True) for v in rng.values()) and len(rng) >= 2, rng)
    s, v = ed.json("GET", "/api/files/service")
    check("admin → files: the service's state", s == 200 and v.get("settings", {}).get("mode") == "round-robin" and all("lag" in n and "served" in n for n in v["nodes"]), v)

    # home dies
    procs["home"].send_signal(signal.SIGKILL)
    procs["home"].wait(timeout=30)
    t0 = time.time()
    st = wait_for("n2 to lead", lambda: (lambda v: v if "files service: " in log("n2") and "leads now" in log("n2") else None)(1), 60)
    took = time.time() - t0
    check(f"home killed: n2 leads within seconds ({took:.1f} s)", st and took < 30, log("n2")[-2000:])
    ed2 = Who()
    s, b = wait_for("admin signing in again (n2 has the secrets)", lambda: (lambda r: r if r[0] == 200 else None)(ed2.sign_in("admin", pw)), 60) or (0, b"")
    check("admin signs in again through the edge", s == 200, b[:300])
    s, h, b = ed2.req("GET", "/api/raw/home/g.txt")
    check("a file in g3 read (two of three nodes)", s == 200 and b == small, (s, h, b[:100]))
    s, h, _ = ed2.req("PUT", "/api/raw/home/after.txt", b"written while home was away\n")
    check("a write in g3 (to n2)", s in (200, 201, 204) and rid.get(h.get("x-osada-node")) == "n2", (s, h))
    s, h, b = ed2.req("GET", "/api/raw/home/after.txt")
    check("... read back", s == 200 and b == b"written while home was away\n", (s, b[:100]))
    s, v = ed2.json("GET", "/api/ls/home")
    check("the listing in g3", s == 200 and "after.txt" in str(v), str(v)[:300])
    al2 = Who()
    wait_for("alice signing in again", lambda: al2.sign_in("alice", "alice-pass-123456")[0] == 200, 60)
    s, h, b = al2.req("GET", "/api/raw/home/pic.bin")
    check("alice's home (on home's disk) unavailable, not wrong", s >= 500 or s == 404, (s, b[:200]))

    # home back
    start("home")
    def follows():
        s, v = ed2.json("GET", "/api/files/service")
        if s != 200 or not isinstance(v, dict):
            return None
        n = {rid[x["node"]]: x for x in v["nodes"]}
        return v if n.get("home", {}).get("role") == "replica" and n["home"].get("synced") and n["home"].get("up") and rid.get(v["leader"]) == "n2" else None
    st = wait_for("home following n2", follows, 90)
    check("home back: a replica of n2", bool(st), st)
    wait_for("home's resync", lambda: "taken whole" in log("home"), 60)
    check("... it took n2's databases whole, its old one kept", "taken whole" in log("home") and os.path.exists(f"{D}/home/shelf.db.before-resync"), log("home")[-1500:])
    lan2 = Who(HB)
    lan2.cookie = ed2.cookie
    s, h, b = lan2.req("GET", "/api/raw/home/after.txt")
    check("home's own listener: the file written while it was away", s == 200 and b == b"written while home was away\n", (s, h, b[:200]))
    s, h, b = wait_for("alice's home back", lambda: (lambda r: r if r[0] == 200 else None)(al2.req("GET", "/api/raw/home/pic.bin")), 30) or (0, {}, b"")
    check("alice's home readable again", s == 200 and b == big, (s, len(b)))
    s, h, _ = lan2.req("PUT", "/api/raw/home/via-home.txt", b"written at home, led by n2\n")
    check("a write at home's listener goes to the leader", s in (200, 201, 204), (s, h))

    # make leader: home again
    s, v = ed2.json("POST", "/api/files/service/handover", {"to": ids["home"]})
    check("make leader: home", s == 200, v)
    st = wait_for("home leading", lambda: (lambda v: v if isinstance(v, dict) and rid.get(v.get("leader")) == "home" and v.get("role") == "leader" else None)(ed2.json("GET", "/api/files/service")[1]), 30)
    check("home leads again", bool(st), st)
    for f, want in [("after.txt", b"written while home was away\n"), ("via-home.txt", b"written at home, led by n2\n"), ("ryw-3.txt", b"read your writes 3\n")]:
        s, h, b = ed2.req("GET", f"/api/raw/home/{f}")
        check(f"after the handover: {f}", s == 200 and b == want, (s, b[:100]))
    s, h, _ = ed2.req("PUT", "/api/raw/home/last.txt", b"last\n")
    check("a write right after the handover: answered by home (passed on, or straight)", s in (200, 201, 204) and rid.get(h.get("x-osada-node")) == "home", (s, h))
    time.sleep(3)  # the edge's next checks
    s, h, _ = ed2.req("PUT", "/api/raw/home/last2.txt", b"last\n")
    check("... and then straight to home", s in (200, 201, 204) and rid.get(h.get("x-osada-node")) == "home" and "x-osada-via" not in h, (s, h))

    # admin → files in a browser (tests/cdp.py), at home's own listener
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import cdp  # noqa: E402
    cdp.BASE = HB
    br = cdp.Browser()
    try:
        br.load("/signin")
        br.wait("!!document.querySelector('#si-name')", 10)
        br.focus("#si-name"); br.type("admin"); br.focus("#si-pw"); br.type(pw); br.key("Enter")
        br.wait("location.pathname === '/'", 10)
        br.errors.clear()  # the sign-in page's own 401 for /api/account
        br.load("/admin/files")
        W = "[...document.querySelectorAll('.win')].find(w => w.querySelector('.titlebar').textContent.includes('the files service'))"
        ok = br.wait(f"!!({W}) && ({W}).textContent.includes('leader') && ({W}).textContent.includes('replica')", 20)
        check("admin → files: the files service's window, who leads, the replicas", bool(ok), br.js(f"({W}) && ({W}).textContent.slice(0, 600)"))
        check("... the mode as saved", br.js("document.querySelector('#spread-mode') && document.querySelector('#spread-mode').value") == "round-robin")
        check("... its three nodes ticked, home first", br.js("[...document.querySelectorAll('.fs-runs')].filter(x => x.checked).map(x => x.dataset.node).join(',')") == ",".join([ids["home"], ids["n2"], ids["n3"]]),
              br.js("[...document.querySelectorAll('.fs-runs')].map(x => x.dataset.node + ':' + x.checked).join(',')"))
        check("... 'make leader' on the replicas", br.js("document.querySelectorAll('.fs-lead').length") == 2)
        br.js("document.querySelector('#spread-mode').value = 'least-busy'; document.querySelector('#spread-mode').dispatchEvent(new Event('change'))")
        check("... a mode changed: node control asks to be saved", bool(br.wait("!!document.querySelector('.bar-save')", 5)))
        check("... no errors on the page", not br.errors, br.errors)
    finally:
        br.close()
finally:
    for p in procs.values():
        try:
            p.send_signal(signal.SIGTERM)
        except Exception:  # noqa: BLE001
            pass
    for p in procs.values():
        try:
            p.wait(timeout=20)
        except Exception:  # noqa: BLE001
            p.kill()

print(f"\n{'all ok' if not failed else f'{len(failed)} failed: ' + ', '.join(failed)}")
if not failed:
    shutil.rmtree(D, ignore_errors=True)
else:
    print(f"logs in {D}")
sys.exit(1 if failed else 0)
