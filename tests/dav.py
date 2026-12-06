#!/usr/bin/env python3
"""Round 40: WebDAV (src/osada1/dav.rs) and locks (locks.rs) against a running osada, with its
osada's pages: passwords, the places, files in and out, folders, copy and move (within a place and
across), PROPPATCH, locks against WebDAV clients and against osada's pages both ways, the desktop
app's questions (/api/desktop/…), a removed password.

    tests/dav.py <base url> <admin name> <admin password>     (tests/dav.sh starts one)
"""
import base64, json, re, sys, urllib.error, urllib.parse, urllib.request, http.cookiejar

BASE, NAME, PW = sys.argv[1].rstrip("/"), sys.argv[2], sys.argv[3]
failed = []


def check(what, cond, detail=""):
    print(("ok   " if cond else "FAIL ") + what + ("" if cond else f"  [{detail}]"))
    if not cond:
        failed.append(what)


def client():
    op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def call(method, path, body=None, raw=False):
        data = body if isinstance(body, bytes) else (None if body is None else json.dumps(body).encode())
        req = urllib.request.Request(BASE + path, method=method, data=data, headers={"x-shelf": "1", "content-type": "application/octet-stream" if isinstance(body, bytes) else "application/json"})
        try:
            with op.open(req, timeout=20) as r:
                b = r.read()
                return r.status, (b if raw else (json.loads(b) if b.strip() else None))
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode(errors="replace")
    return call


def dav(user, pw):
    auth = "Basic " + base64.b64encode(f"{user}:{pw}".encode()).decode()

    def call(method, path, body=None, headers=None):
        h = {"authorization": auth} if pw is not None else {}
        h.update(headers or {})
        data = body.encode() if isinstance(body, str) else body
        req = urllib.request.Request(BASE + path, method=method, data=data, headers=h)
        try:
            with urllib.request.urlopen(req, timeout=20) as r:
                return r.status, {k.lower(): v for k, v in r.headers.items()}, r.read()
        except urllib.error.HTTPError as e:
            return e.code, {k.lower(): v for k, v in e.headers.items()}, e.read()
    return call


def q(s):
    return urllib.parse.quote(s)


PROPS = '<?xml version="1.0"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/><D:getcontentlength/><D:getetag/><D:lockdiscovery/><Z:nothing xmlns:Z="urn:z"/></D:prop></D:propfind>'
LOCK = '<?xml version="1.0" encoding="utf-8"?><D:lockinfo xmlns:D="DAV:"><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype><D:owner>{}</D:owner></D:lockinfo>'


def hrefs(body):
    """The responses' hrefs of a multistatus."""
    return [urllib.parse.unquote(x.decode()) for x in re.findall(rb"<D:response><D:href>([^<]*)</D:href>", body or b"")]


# ---- the people and their passwords
a = client()
s, _ = a("POST", "/api/signin", {"name": NAME, "password": PW})
check("the administrator signs in", s == 200, s)
s, v = a("POST", "/api/admin/users", {"name": "petr", "display": "Petr", "ou": 1, "password": "petr-pass-123456"})
check("a second account, petr", s == 200, (s, v))
b = client()
s, _ = b("POST", "/api/signin", {"name": "petr", "password": "petr-pass-123456"})
check("petr signs in", s == 200, s)
s, pa = a("POST", "/api/account/dav-passwords", {"name": "test desktop"})
check("a desktop / WebDAV password made", s == 200 and pa["password"].startswith("osd-") and pa["user"] == NAME, (s, pa))
s, pb = b("POST", "/api/account/dav-passwords", {"name": "petr's"})
s2, lst = a("GET", "/api/account/dav-passwords")
check("listed without the password", s2 == 200 and [p["name"] for p in lst["passwords"]] == ["test desktop"] and pa["password"] not in json.dumps(lst) and all("password" not in p for p in lst["passwords"]), lst)
A, B = dav(NAME, pa["password"]), dav("petr", pb["password"])

# ---- signing in
s, h, _ = dav(NAME, None)("PROPFIND", "/dav/", headers={"depth": "0"})
check("no credentials: 401 with Basic", s == 401 and "Basic" in h.get("www-authenticate", ""), (s, h))
s, _, _ = dav(NAME, "osd-wrong")("PROPFIND", "/dav/", headers={"depth": "0"})
check("a wrong password: 401", s == 401, s)
s, _, _ = dav(NAME, PW)("PROPFIND", "/dav/", headers={"depth": "0"})
check("the osada password is no WebDAV password", s == 401, s)
s, _, _ = dav("petr", pa["password"])("PROPFIND", "/dav/", headers={"depth": "0"})
check("another's password with one's name: 401", s == 401, s)
s, h, _ = A("OPTIONS", "/dav/")
check("OPTIONS: DAV 1, 2", s == 200 and h.get("dav", "").replace(" ", "") == "1,2", (s, h))

# ---- the places
s, h, body = A("PROPFIND", "/dav/", headers={"depth": "1"})
names = hrefs(body)
check("the top folder: Home and Shared with me", s == 207 and "/dav/Home/" in names and "/dav/Shared with me/" in names, (s, names))
s, _, _ = A("PROPFIND", "/dav/", headers={"depth": "infinity"})
check("Depth: infinity refused", s == 403, s)

# ---- folders and files
s, _, _ = A("MKCOL", "/dav/Home/docs")
check("MKCOL", s == 201, s)
s, _, _ = A("MKCOL", "/dav/Home/docs")
check("MKCOL again: 405", s == 405, s)
s, _, _ = A("MKCOL", "/dav/Home/nothere/x")
check("MKCOL without the folder above: 409", s == 409, s)
s, h, _ = A("PUT", "/dav/Home/docs/a%20b.txt", b"hello dav")
check("PUT a new file: 201 with an etag", s == 201 and h.get("etag"), (s, h))
s, _, body = A("GET", "/dav/Home/docs/a%20b.txt")
check("GET it back", s == 200 and body == b"hello dav", (s, body))
s, h2, _ = A("PUT", "/dav/Home/docs/a%20b.txt", b"hello again", {"if-match": h.get("etag")})
check("PUT over it with If-Match: 204", s == 204, s)
s, _, _ = A("PUT", "/dav/Home/docs/a%20b.txt", b"x", {"if-match": h.get("etag")})
check("PUT with an old If-Match: 412", s == 412, s)
s, ls = a("GET", "/api/ls/home/docs")
check("osada's page sees it", s == 200 and [e["name"] for e in ls["entries"]] == ["a b.txt"], (s, ls))
s, _, body = A("PROPFIND", "/dav/Home/docs/", PROPS, {"depth": "1", "content-type": "application/xml"})
check("PROPFIND Depth 1: the folder and the file", s == 207 and hrefs(body) == ["/dav/Home/docs/", "/dav/Home/docs/a b.txt"], (s, hrefs(body)))
check("its length and etag, the unknown property 404", b"<D:getcontentlength>11</D:getcontentlength>" in body and b"<D:getetag>" in body and b"HTTP/1.1 404" in body and b'xmlns:x="urn:z"' in body, body[:600])
s, _, body = A("GET", "/dav/~home/docs/")
check("the place by its id (~home), a folder as a page", s == 200 and b"a b.txt" in body, (s, body[:200]))

# ---- a lock against osada's pages
s, h, body = A("LOCK", "/dav/Home/docs/a%20b.txt", LOCK.format("LibreOffice"), {"timeout": "Second-300", "depth": "0"})
tok = h.get("lock-token", "").strip("<>")
check("LOCK: 200 and a token", s == 200 and tok.startswith("urn:uuid:") and tok.encode() in body, (s, h, body[:300]))
s, _, _ = A("PUT", "/dav/Home/docs/a%20b.txt", b"no token")
check("PUT without the token: 423", s == 423, s)
s, _, _ = A("PUT", "/dav/Home/docs/a%20b.txt", b"with the token", {"if": f"(<{tok}>)"})
check("PUT with it: 204", s == 204, s)
s, v = a("PUT", "/api/raw/home/docs/a%20b.txt", b"from the page")
check("osada's page cannot save it: 423, who and in what", s == 423 and "has it open in LibreOffice" in str(v), (s, v))
s, v = a("POST", "/api/rm", {"loc": "home", "paths": ["docs"]})
check("nor delete the folder it is in", s == 423, (s, v))
s, ls = a("GET", "/api/ls/home/docs")
lk = ls["entries"][0].get("lock") if s == 200 else None
check("the listing marks it", lk and lk["app"] == "LibreOffice" and lk["mine"] is True, ls)
s, one = a("GET", "/api/ls/home/docs/a%20b.txt")
check("the file's page: read only, and why", s == 200 and one["write"] is False and one["file"]["lock"]["user"] == NAME, one)
s, _, _ = A("LOCK", "/dav/Home/docs/a%20b.txt", LOCK.format("another"), {"depth": "0"})
check("a second lock: 423", s == 423, s)
s, h, body = A("LOCK", "/dav/Home/docs/a%20b.txt", None, {"if": f"(<{tok}>)", "timeout": "Second-600"})
check("a refresh (no body, If): 200, the new timeout", s == 200 and b"Second-6" in body, (s, body[:300]))
s, _, _ = A("LOCK", "/dav/Home/docs/a%20b.txt", None, {"if": "(<urn:uuid:nope>)"})
check("a refresh of no lock: 412", s == 412, s)

# ---- shared with petr: he sees who has it
s, v = a("POST", "/api/shares", {"loc": "home", "path": "docs", "user": "petr", "write": True})
check("docs shared with petr, writable", s == 200, (s, v))
s, _, body = B("PROPFIND", "/dav/Shared%20with%20me/", None, {"depth": "1"})
check("petr: Shared with me/docs", s == 207 and "/dav/Shared with me/docs/" in hrefs(body), (s, hrefs(body)))
s, _, body = B("PROPFIND", "/dav/Shared%20with%20me/docs/a%20b.txt", PROPS, {"depth": "0"})
check("petr sees the lock, LibreOffice's", s == 207 and b"<D:owner>LibreOffice</D:owner>" in body, body[:500])
s, _, _ = B("LOCK", "/dav/Shared%20with%20me/docs/a%20b.txt", LOCK.format("petr's LibreOffice"), {"depth": "0"})
check("petr cannot lock it: 423", s == 423, s)
s, _, _ = B("UNLOCK", "/dav/Shared%20with%20me/docs/a%20b.txt", None, {"lock-token": f"<{tok}>"})
check("nor unlock it: 403", s == 403, s)
s, _, me = B("GET", "/api/desktop/me")
me = json.loads(me) if s == 200 else {}
sloc = next((x["loc"] for x in me.get("shared", []) if x["name"] == "docs"), None)
check("the desktop app's places, with the share's id", s == 200 and me["user"] == "petr" and sloc, me)
s, _, who = B("GET", f"/api/desktop/who/{sloc}/{q('a b.txt')}")
who = json.loads(who) if s == 200 else {}
check("who: the lock is the administrator's, not petr's", s == 200 and who["lock"]["user"] == NAME and who["lock"]["mine"] is False and who["write"] is True, who)
s, op = b("POST", "/api/edit/open", {"loc": sloc, "path": "a b.txt"})
check("petr's editor hears of the lock as it opens", s == 200 and op.get("lock", {}).get("app") == "LibreOffice", op)
b("POST", "/api/edit/close", {"id": op.get("id")})
s, _, _ = A("UNLOCK", "/dav/Home/docs/a%20b.txt", None, {"lock-token": f"<{tok}>"})
check("UNLOCK: 204", s == 204, s)
s, v = a("PUT", "/api/raw/home/docs/a%20b.txt", b"from the page")
check("then osada's page saves it", s == 200, (s, v))

# ---- an editing in osada's pages against a lock
s, op = b("POST", "/api/edit/open", {"loc": sloc, "path": "a b.txt"})
check("petr edits it in the browser", s == 200 and op.get("lock") is None, op)
s, _, body = A("LOCK", "/dav/Home/docs/a%20b.txt", LOCK.format("LibreOffice"), {"depth": "0"})
check("then no lock for the administrator: 423", s == 423, (s, body[:200]))
s, _, body = A("PROPFIND", "/dav/Home/docs/a%20b.txt", PROPS, {"depth": "0"})
check("a program asking sees who: petr in the browser", b"petr (osada in the browser)" in body, body[:600])
s, _, who = A("GET", f"/api/desktop/who/home/docs/{q('a b.txt')}")
who = json.loads(who) if s == 200 else {}
check("the desktop app's who: petr, editing", s == 200 and who["lock"] is None and who["open"] == [{"user": "petr", "since": who["open"][0]["since"], "view": False, "me": False}], who)
b("POST", "/api/edit/close", {"id": op.get("id")})
s, h, _ = A("LOCK", "/dav/Home/docs/a%20b.txt", LOCK.format("LibreOffice"), {"depth": "0"})
tok = h.get("lock-token", "").strip("<>")
check("petr gone: the lock is given", s == 200 and tok, s)

# ---- move, copy, delete; locks go with what they lock
s, _, _ = A("MOVE", "/dav/Home/docs/a%20b.txt", None, {"destination": BASE + "/dav/Home/docs/c.txt"})
check("MOVE of a locked file without its token: 423", s == 423, s)
s, _, _ = A("MOVE", "/dav/Home/docs/a%20b.txt", None, {"destination": BASE + "/dav/Home/docs/c.txt", "if": f"(<{tok}>)"})
check("with it: 201", s == 201, s)
s, ls = a("GET", "/api/ls/home/docs")
check("moved, and the lock went with the old name", s == 200 and [e["name"] for e in ls["entries"]] == ["c.txt"] and "lock" not in ls["entries"][0], ls)
s, _, _ = A("COPY", "/dav/Home/docs/", None, {"destination": "/dav/Home/docs2/"})
check("COPY of a folder: 201", s == 201, s)
s, _, body = A("GET", "/dav/Home/docs2/c.txt")
check("with what is in it", s == 200 and body == b"from the page", (s, body))
s, _, _ = A("COPY", "/dav/Home/docs/c.txt", None, {"destination": "/dav/Home/docs2/c.txt", "overwrite": "F"})
check("COPY onto something with Overwrite: F: 412", s == 412, s)
s, _, _ = A("COPY", "/dav/Home/docs/c.txt", None, {"destination": "/dav/Home/docs2/c.txt"})
check("and with Overwrite: 204", s == 204, s)
s, _, _ = A("MOVE", "/dav/Home/docs2/", None, {"destination": "/dav/Shared%20with%20me/x"})
check("MOVE into the shared folder's top: refused", s in (403, 404), s)
s, _, _ = B("COPY", "/dav/Shared%20with%20me/docs/c.txt", None, {"destination": "/dav/Home/from-admin.txt"})
check("petr copies a shared file into his home (across places): 201", s == 201, s)
s, _, body = B("GET", "/dav/Home/from-admin.txt")
check("it is there", s == 200 and body == b"from the page", (s, body))
s, _, _ = A("DELETE", "/dav/Home/docs2/")
check("DELETE a folder: 204", s == 204, s)
s, _, _ = A("DELETE", "/dav/Home/")
check("a place itself cannot be deleted", s == 403, s)
s, _, body = A("PROPPATCH", "/dav/Home/docs/c.txt", '<?xml version="1.0"?><D:propertyupdate xmlns:D="DAV:" xmlns:Z="urn:schemas-microsoft-com:"><D:set><D:prop><Z:Win32LastModifiedTime>Wed, 01 Jan 2025 00:00:00 GMT</Z:Win32LastModifiedTime></D:prop></D:set></D:propertyupdate>')
check("PROPPATCH: 207, taken", s == 207 and b"200 OK" in body, (s, body[:300]))
s, ls = a("GET", "/api/ls/home/docs")
check("its modification time set", s == 200 and ls["entries"][0]["mtime"] == 1735689600, ls)
s, h, _ = A("LOCK", "/dav/Home/docs/new.odt", LOCK.format("osada desktop"), {"depth": "0"})
check("LOCK of a new name: 201, an empty file", s == 201, s)
s, _, body = A("GET", "/dav/Home/docs/new.odt")
check("empty", s == 200 and body == b"", (s, body))
A("UNLOCK", "/dav/Home/docs/new.odt", None, {"lock-token": h.get("lock-token", "")})

# ---- the password removed
s, _ = a("DELETE", f"/api/account/dav-passwords/{pa['id']}")
s2, _, _ = A("PROPFIND", "/dav/", None, {"depth": "0"})
check("a removed password no longer signs in", s == 200 and s2 == 401, (s, s2))

print("all passed" if not failed else f"{len(failed)} failed: " + "; ".join(failed))
sys.exit(1 if failed else 0)
