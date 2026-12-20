#!/usr/bin/env -S python3 -I
"""osada desktop (GTK) end to end: the app on an osada drop-in, driven through its debug socket.
   test_gtk.py <server> <admin> <password file>
Fakes: /t/fakeedit (a program holding the file open, appending on request; the default for
text/plain), /t/fakebrowser (writes its arguments to /tmp/browser.log)."""
import base64, http.cookiejar, json, os, shutil, socket, struct, subprocess, sys, time, urllib.request, zlib

SERVER, ADMIN, PWFILE = sys.argv[1], sys.argv[2], sys.argv[3]
APW = open(PWFILE).read().strip()
SOCK = os.environ.get("OSADA_DESKTOP_DEBUG", "/tmp/dbg.sock")
OK, FAIL = 0, 0


def check(name, cond, info=""):
    global OK, FAIL
    if cond:
        OK += 1
        print("ok  ", name, flush=True)
    else:
        FAIL += 1
        print("FAIL", name, str(info)[:600], flush=True)


def dbg(obj):
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(320)
    s.connect(SOCK)
    s.sendall((json.dumps(obj) + "\n").encode())
    b = b""
    while not b.endswith(b"\n"):
        c = s.recv(65536)
        if not c:
            break
        b += c
    s.close()
    return json.loads(b or b"null")


def until(f, secs=30):
    end = time.time() + secs
    last = None
    while time.time() < end:
        try:
            last = f()
            if last:
                return last
        except Exception as e:
            last = e
        time.sleep(0.4)
    return None


def st():
    return dbg({"state": True})


def item(name):
    return next((i for i in st()["open"] if i["name"] == name), None)


def png_colours(path):
    """the colours of a PNG (8-bit RGB / RGBA), counted"""
    d = open(path, "rb").read()
    i, w, h, ct, idat = 8, 0, 0, 6, b""
    while i < len(d):
        n, t = struct.unpack(">I4s", d[i:i + 8])
        c = d[i + 8:i + 8 + n]
        i += 12 + n
        if t == b"IHDR":
            w, h, _, ct = struct.unpack(">IIBB", c[:10])
        elif t == b"IDAT":
            idat += c
    bpp = 4 if ct == 6 else 3
    raw, stride, prev, p, count = zlib.decompress(idat), w * bpp, bytearray(w * bpp), 0, {}
    for y in range(h):
        f, line = raw[p], bytearray(raw[p + 1:p + 1 + stride])
        p += 1 + stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            cc = prev[x - bpp] if x >= bpp else 0
            if f == 1:
                line[x] = (line[x] + a) & 255
            elif f == 2:
                line[x] = (line[x] + b) & 255
            elif f == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                pa, pb, pc = abs(b - cc), abs(a - cc), abs(a + b - 2 * cc)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else cc)) & 255
        for x in range(0, stride, bpp):
            k = "#%02x%02x%02x" % (line[x], line[x + 1], line[x + 2])
            count[k] = count.get(k, 0) + 1
        prev = line
    return count


def shot(name):
    path = f"/tmp/{name}.png"
    r = until(lambda: (lambda x: x if x and x.get("ok") else None)(dbg({"shot": path})), 15) or dbg({"shot": path})
    if not r or not r.get("ok"):
        return {}, r
    c = png_colours(path)
    return c, max(c, key=c.get)


XDO = bool(os.environ.get("DISPLAY")) and shutil.which("xdotool")


def right_click(name):
    """the right button pressed on an entry's name, as a mouse does (X11: xdotool)"""
    w = dbg({"where": name})
    g = subprocess.run(["xdotool", "search", "--name", "^osada$", "getwindowgeometry", "--shell"], capture_output=True, text=True).stdout
    geo = dict(l.split("=", 1) for l in g.splitlines() if "=" in l)
    x, y = int(geo.get("X", 0)) + int(w["x"]), int(geo.get("Y", 0)) + int(w["y"])
    subprocess.run(["xdotool", "mousemove", str(x), str(y)])
    time.sleep(0.3)
    subprocess.run(["xdotool", "click", "3"])
    print("  (right button at", x, y, "from", w, geo.get("X"), geo.get("Y"), ")", flush=True)
    return until(lambda: (lambda p: p if p and p.get("open") else None)(dbg({"popover": True})), 10) or {}


# a second WebDAV password: "someone else" on the server's side
jar = http.cookiejar.CookieJar()
op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))


def api(path, body, method="POST"):
    r = urllib.request.Request(SERVER + path, data=json.dumps(body).encode(), headers={"content-type": "application/json", "x-shelf": "1"}, method=method)
    return json.loads(op.open(r, timeout=60).read() or b"{}")


api("/api/login", {"username": ADMIN, "password": APW})
PW2 = api("/api/account/dav-passwords", {"name": "the test's other side"})["password"]
AUTH = "Basic " + base64.b64encode(f"{ADMIN}:{PW2}".encode()).decode()


def dav(method, path, body=None, headers=None):
    h = {"authorization": AUTH}
    h.update(headers or {})
    r = urllib.request.Request(SERVER + path, data=body, headers=h, method=method)
    try:
        with urllib.request.urlopen(r, timeout=60) as x:
            return x.status, x.read(), dict(x.headers)
    except urllib.error.HTTPError as e:
        return e.code, e.read(), dict(e.headers)


LOCKBODY = b'<?xml version="1.0"?><d:lockinfo xmlns:d="DAV:"><d:lockscope><d:exclusive/></d:lockscope><d:locktype><d:write/></d:locktype><d:owner>the other side</d:owner></d:lockinfo>'


def lock(path):
    s, _, h = dav("LOCK", path, LOCKBODY, {"timeout": "Second-600", "content-type": "application/xml"})
    return s, (h.get("Lock-Token") or h.get("lock-token") or "").strip("<>")


def who(p):
    s, b, _ = dav("GET", "/api/desktop/who/home/" + p)
    return json.loads(b) if s == 200 else {"status": s}


for n, body in [("test.txt", b"hello\n"), ("doc.odt", b"PK not really\n"), ("locked.txt", b"someone has it\n")]:
    dav("PUT", "/dav/~home/" + n, body)

# 1. not signed in: the settings; signing in makes this computer's WebDAV password
check("debug socket", until(lambda: os.path.exists(SOCK) and st(), 30))
check("settings first when not signed in", "settings-window" in (until(lambda: st()["windows"], 20) or []), st())
dbg({"set": ["server", SERVER]})
dbg({"set": ["user", ADMIN]})
dbg({"set": ["account-pw", APW]})
dbg({"click": "sign-in"})
check("signed in (a WebDAV password of its own)", until(lambda: st()["paired"], 60), dbg({"get": "pair-status"}))
check("the password in a 0600 file (no keyring here)", st()["pw_in_file"] and oct(os.stat(os.path.expanduser("~/.config/osada-desktop/password")).st_mode & 0o777) == "0o600")
check("password not given out by the debug socket", dbg({"get": "account-pw"}).get("text") is None)
check("office: the system's default browser unless set", "default browser" in (dbg({"get": "browser-now"}).get("text") or ""), dbg({"get": "browser-now"}))
dbg({"set": ["browser", "/t/fakebrowser"]})
check("browser setting", st()["browser"] == "/t/fakebrowser", dbg({"get": "browser-now"}))

# 2. the files
dbg({"show": "files"})
dbg({"go": ["home", ""]})
names = until(lambda: [e["name"] for e in st()["entries"]] or None, 30) or []
check("files window lists home", "test.txt" in names and "doc.odt" in names, names)

# 2b. osada's look: x11 at night (the account set none in osada), the menu on the right button as
# drawn, then the account's modern look from osada, then day here
lk = dbg({"look": True})
check("look: x11 at night (as the account has it in osada)", lk.get("base") == "x11" and lk.get("night") is True and any("look-x11" in w["classes"] for w in lk["windows"]), lk)
c, top = shot("x11-night")
check("x11 night: osada's colours (the list #17110c; the place's tag in the accent)", top == "#17110c" and c.get("#3b8a3e", 0) > 150, (top, c.get("#3b8a3e"), sorted(c.items(), key=lambda x: -x[1])[:6]))
if XDO:
    pop = right_click("test.txt")
    texts = [i["text"] for i in pop.get("items", [])]
    check("right button on a file: its menu, every choice drawn", all(t in texts for t in ["Read only", "Download…", "In the browser", "Rename…", "Delete"]) and all(i["w"] > 20 and i["h"] > 6 for i in pop["items"]), pop)
    # the one under the pointer inverted (x11: the page's colour on the accent), the rest osada's text colour
    check("... in the look's colours (osada's text; the one pointed at inverted)", pop.get("items") and all(i["fg"] in ("#ddd2c4", "#17110c") for i in pop["items"]) and sum(i["fg"] == "#17110c" for i in pop["items"]) <= 1, pop.get("items"))
    subprocess.run(["xdotool", "key", "Escape"])
    check("... Escape closes it", until(lambda: not dbg({"popover": True}).get("open"), 5), dbg({"popover": True}))
api("/api/me/prefs", {"name": "skin", "value": "modern"}, "PUT")
dbg({"click": "refresh"})
lk = until(lambda: (lambda l: l if l.get("base") == "modern" else None)(dbg({"look": True})), 20) or dbg({"look": True})
check("the account's look in osada changed to modern: the app follows", lk.get("base") == "modern" and any("look-modern" in w["classes"] for w in lk["windows"]), lk)
names = until(lambda: [e["name"] for e in st()["entries"]] or None, 30) or []
c, top = shot("modern-night")
check("modern night: osada's colours (the page #0f1217)", top == "#0f1217", (top, sorted(c.items(), key=lambda x: -x[1])[:6]))
check("modern: the menu at the left with the places", "error" not in dbg({"get": "place-0"}), dbg({"get": "place-0"}))
dbg({"click": "mode"})
lk = until(lambda: (lambda l: l if l.get("night") is False else None)(dbg({"look": True})), 10) or dbg({"look": True})
c, top = shot("modern-day")
check("day here (the mode button): osada's day colours (the page #f3f5f8)", lk.get("night") is False and top == "#f3f5f8", (lk, top))
if XDO:
    pop = right_click("test.txt")
    check("modern day: the menu drawn, its words dark (#1a1f27)", pop.get("items") and all(i["fg"] == "#1a1f27" and i["w"] > 20 for i in pop["items"]), pop)
    subprocess.run(["xdotool", "key", "Escape"])
    until(lambda: not dbg({"popover": True}).get("open"), 5)
# back to the x11 night for the rest
api("/api/me/prefs", {"name": "skin", "value": "x11"}, "PUT")
dbg({"click": "mode"})
dbg({"click": "refresh"})
lk = until(lambda: (lambda l: l if l.get("base") == "x11" and l.get("night") else None)(dbg({"look": True})), 20) or dbg({"look": True})
check("back to x11 at night", lk.get("base") == "x11" and lk.get("night") is True, lk)
names = until(lambda: [e["name"] for e in st()["entries"]] or None, 30) or []

# 3. a text file: the system's program (fakeedit), locked, saves up, closed: unlocked
dbg({"activate": "test.txt"})
it = until(lambda: item("test.txt"), 30)
check("opened in fakeedit, to edit, locked", it and it["mode"] == "edit" and it["locked"] and it["app_name"] == "Fake Editor", st())
check("osada shows the lock", "Fake Editor" in (who("test.txt").get("lock") or {}).get("app", ""), who("test.txt"))
check("its save went up", until(lambda: b"edited by fakeedit" in dav("GET", "/dav/~home/test.txt")[1], 30), dav("GET", "/dav/~home/test.txt")[1])
check("seen in use", until(lambda: (item("test.txt") or {}).get("seen"), 20), item("test.txt"))
open("/tmp/fe-test.txt.close", "w").close()
check("closed: done by itself", until(lambda: item("test.txt") is None, 30), st()["open"])
check("closed: the lock ended", who("test.txt").get("lock") is None, who("test.txt"))
check("closed: the copy put away", any(os.scandir(os.path.expanduser("~/.local/share/osada-desktop/closed"))))
os.remove("/tmp/fe-test.txt.close")

# 4. the lock lost to someone else: the save goes next to it as a copy
dbg({"activate": "test.txt"})
it = until(lambda: (lambda i: i if i and i["locked"] and i["seen"] else None)(item("test.txt")), 30)
check("open again", it, st()["open"])
if it:
    dbg({"drop_lock": it["id"]})
    s, tok = lock("/dav/~home/test.txt")
    check("the other side has the lock", s in (200, 201) and tok, s)
    open("/tmp/fe-test.txt.again", "w").close()
    copy = until(lambda: (item("test.txt") or {}).get("copy_name"), 40)
    check("saved next to it as a copy", copy and copy.startswith("test (admin's copy,"), (st()["open"], st()["notes"][-3:]))
    check("the person told", any("saved next to it" in n for n in st()["notes"]), st()["notes"][-3:])
    dav("UNLOCK", "/dav/~home/test.txt", None, {"lock-token": f"<{tok}>"})
    dbg({"done": it["id"]})
    check("done", item("test.txt") is None, st()["open"])
open("/tmp/fe-test.txt.close", "w").close()
time.sleep(1)

# 5. someone else has it: the question; "open a copy"
s, tok2 = lock("/dav/~home/locked.txt")
dbg({"answer": "1"})
dbg({"activate": "locked.txt"})
c = until(lambda: item("locked (copy).txt"), 30)
check("someone has it: a copy opened to edit", c and c["mode"] == "edit" and c["locked"], (st()["open"], st()["notes"][-3:]))
check("the copy is in osada", dav("GET", "/dav/~home/locked%20(copy).txt")[0] == 200)
if c:
    dbg({"done": c["id"]})
open("/tmp/fe-locked (copy).txt.close", "w").close()
# and "read only"
dbg({"answer": "0"})
dbg({"activate": "locked.txt"})
r = until(lambda: item("locked.txt"), 30)
check("someone has it: read only", r and r["mode"] == "read" and not r["locked"], st()["open"])
check("read only here too", r and not os.access(r["local"], os.W_OK) or os.getuid() == 0 and r and (os.stat(r["local"]).st_mode & 0o222) == 0)
if r:
    dbg({"done": r["id"]})
open("/tmp/fe-locked.txt.close", "w").close()
dav("UNLOCK", "/dav/~home/locked.txt", None, {"lock-token": f"<{tok2}>"})

# 6. office files: osada's office in the browser
try:
    os.remove("/tmp/browser.log")
except FileNotFoundError:
    pass
dbg({"activate": "doc.odt"})
log = until(lambda: open("/tmp/browser.log").read(), 15) or ""
check("office file in osada's office (the browser)", "/edit/home/doc.odt" in log, log)
check("not opened here", item("doc.odt") is None)
# the menu: read only in a program (X11: the right button and the choice clicked in the menu)
if XDO:
    pop = right_click("test.txt")
    check("menu open on the right button", pop.get("open"), pop)
    dbg({"popkey": "Read only"})
else:
    dbg({"menu": ["test.txt", "ctx-read"]})
r = until(lambda: item("test.txt"), 30)
check("menu: read only", r and r["mode"] == "read", st()["open"])
if r:
    dbg({"done": r["id"]})
open("/tmp/fe-test.txt.close", "w").close()

# 7. upload, new folder
open("/tmp/up.txt", "w").write("up\n")
dbg({"upload": ["/tmp/up.txt"]})
check("uploaded", dav("GET", "/dav/~home/up.txt")[1] == b"up\n")
dbg({"upload": ["/tmp/up.txt"]})
check("uploaded again: a name of its own", dav("GET", "/dav/~home/up%20(2).txt")[0] == 200)

# 8. synced folders (osada-sync)
dbg({"show": "settings"})
stt = until(lambda: (lambda t: t if t and "asking" not in t else None)(dbg({"get": "sync-state"}).get("text")), 30)
check("osada-sync found", stt and "not set up yet" in stt, stt)
dbg({"click": "sync-setup"})
stt = until(lambda: (lambda t: t if t and f"{ADMIN} at" in t else None)(dbg({"get": "sync-state"}).get("text")), 60)
check("osada-sync set up with this computer's password", stt, (dbg({"get": "sync-state"}), dbg({"get": "sync-msg"})))
os.makedirs(os.path.expanduser("~/SyncHere"), exist_ok=True)
open(os.path.expanduser("~/SyncHere/a.txt"), "w").write("synced\n")
dbg({"set": ["sync-local", os.path.expanduser("~/SyncHere")]})
check("remote folder suggested", dbg({"get": "sync-remote"}).get("text") == "Home/SyncHere", dbg({"get": "sync-remote"}))
dbg({"click": "sync-add"})
check("synced up", until(lambda: dav("GET", "/dav/~home/SyncHere/a.txt")[1] == b"synced\n", 90), dbg({"get": "sync-msg"}))
check("the pair listed", until(lambda: dbg({"get": "sync-pair-0"}).get("text"), 30), dbg({"get": "sync-msg"}))

# 9. signing out
dbg({"answer": "0"})
dbg({"click": "unpair"})
check("signed out", until(lambda: not st()["paired"], 30), st())
check("password file gone", not os.path.exists(os.path.expanduser("~/.config/osada-desktop/password")))

print(f"\n{OK} ok, {FAIL} fail", flush=True)
dbg({"quit": True}) if os.path.exists(SOCK) else None
sys.exit(1 if FAIL else 0)
