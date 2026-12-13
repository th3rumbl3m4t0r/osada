"""The webmail inside osada (Round 51), run by tests/webmail.sh: a drop-in home whose mail instance
is a real Stalwart (behind tests/jmap_shim.py), maildot from the package's zip. anna opens mail:
osada's page with maildot in a frame, signed in through osada by itself, her inbox from the mail
server through /mail/srv; a message put in through the same way shows; the frame never leaves
osada's address. What /mail/srv refuses: no token, another person's token, not JMAP; admin (no
mailbox) has no mail.

    python3 -I tests/ui_webmail.py <http://127.0.0.1:port> <work dir> <Stalwart admin user:password file>
"""
import base64
import json
import os
import sys
import time
import urllib.error
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

cdp.BASE, D, CRED = sys.argv[1], sys.argv[2], sys.argv[3]
check = cdp.Check()
admin_pw = dict(l.split(": ", 1) for l in open(D + "/home/node/first-admin").read().splitlines() if ": " in l)["password"]
PW = open(D + "/pw").read().strip()
UPW = "a long password 1"
ADM = "Basic " + base64.b64encode(open(CRED).read().strip().encode()).decode()


def req(method, url, body=None):
    r = urllib.request.Request(url, method=method, headers={"Authorization": ADM, "Content-Type": "application/json"}, data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(r, timeout=20) as f:
            return json.loads(f.read())
    except urllib.error.HTTPError as e:
        return {"http": e.code, "body": e.read().decode()[:300]}


s = req("GET", "http://127.0.0.1:8080/jmap/session")
ACCT = s["primaryAccounts"]["urn:stalwart:jmap"]


def mcall(m, a):
    a["accountId"] = ACCT
    return req("POST", "http://127.0.0.1:8080/jmap/", {"using": ["urn:ietf:params:jmap:core", "urn:stalwart:jmap"], "methodCalls": [[m, a, "0"]]})["methodResponses"][0][1]


def api(b, method, path, body=None):
    js = f"fetch({json.dumps(path)}, {{method: {json.dumps(method)}, headers: {{'content-type': 'application/json', 'x-shelf': '1'}}{', body: ' + json.dumps(json.dumps(body)) if body is not None else ''}}}).then(async r => [r.status, await r.json().catch(() => null)])"
    return b.js(js)


def raw(b, method, path, token=None, body=None, ctype="application/json"):
    """A request as maildot makes them: [status, text]."""
    hdr = {"content-type": ctype}
    if token:
        hdr["authorization"] = "Bearer " + token
    js = f"fetch({json.dumps(path)}, {{method: {json.dumps(method)}, headers: {json.dumps(hdr)}{', body: ' + json.dumps(body) if body is not None else ''}}}).then(async r => [r.status, await r.text()])"
    return b.js(js)


def until(f, secs=20):
    end = time.time() + secs
    while time.time() < end:
        try:
            v = f()
            if v:
                return v
        except Exception:
            pass
        time.sleep(0.4)
    return False


def signin(name, pw):
    b = cdp.Browser()
    b.load("/signin")
    b.wait("!!document.querySelector('#si-name')")
    b.focus("#si-name"); b.type(name); b.focus("#si-pw"); b.type(pw); b.key("Enter")
    return b, b.wait("!!document.querySelector('#who a.navlink')", 15)


FR = "document.querySelector('#mail-frame')"
FD = FR + ".contentDocument"

mcall("x:SpamPyzor/set", {"update": {"singleton": {"enable": False}}})
dom = mcall("x:Domain/set", {"create": {"d": {"name": "one.example.org"}}})["created"]["d"]["id"]
for n in ("anna", "bob"):
    made = mcall("x:Account/set", {"create": {"a": {"@type": "User", "name": n, "domainId": dom}}})["created"]["a"]["id"]
    u = mcall("x:Account/set", {"update": {made: {"credentials": {"0": {"@type": "Password", "secret": PW}}}}})
    check(f"Stalwart: {n}@one.example.org", made in (u.get("updated") or {}), u)

browsers = []
try:
    A, ok = signin("admin", admin_pw)
    browsers.append(A)
    check("admin signed in", ok)
    p = api(A, "GET", "/api/admin/overview")[1]["placement"]
    home = list(p["nodes"])[0]
    root = [k for k, o in p["ous"].items() if o.get("parent") is None][0]
    p["ous"][root]["links"]["mail"] = {"node": home, "enforced": False}
    p["modules"]["mail"] = {"kind": "mail", "title": "Mail", "node": home, "host": "mail.example.org", "upstream": "tls://127.0.0.1:8443"}
    check("the mail instance", api(A, "POST", "/api/admin/placement", p)[0] == 200)
    for n in ("anna", "bob"):
        r = until(lambda: (lambda x: x if x[0] == 200 else None)(api(A, "POST", "/api/admin/users", {"name": n, "display": n.title(), "ou": int(root), "password": UPW})), 30)
        check(f"user {n}", r and r[0] == 200, r)
    uid = {u["name"]: u["id"] for u in api(A, "POST", "/api/admin/table/users", {"limit": 50})[1]["rows"]}
    check("the mail instance answers", until(lambda: api(A, "GET", "/api/admin/mail?instance=mail")[1].get("result") is not None, 30))
    for n in ("anna", "bob"):
        r = api(A, "POST", "/api/admin/mail/action", {"op": "mailbox_set", "user": uid[n], "address": f"{n}@one.example.org"})
        check(f"{n}'s mailbox", r[0] == 200, r)
    # the node makes the webmail's sign-in client once the instance has a name; osada 0.1's side
    # takes it in on its next round (up to a minute)
    check("the webmail's sign-in client", until(lambda: any(c.get("name") == "maildot" for c in (api(A, "GET", "/api/oidc/clients")[1] or {}).get("clients", [])), 120))
    me = api(A, "GET", "/api/me")[1]
    check("admin (no mailbox): no mail", not any(a["name"] == "mail" for a in me.get("apps", [])), me.get("apps"))

    AN, ok = signin("anna", UPW); browsers.append(AN); check("anna signed in", ok)
    me = until(lambda: (lambda m: m if any(a["name"] == "mail" for a in m.get("apps", [])) else None)(api(AN, "GET", "/api/me")[1]), 20)
    mail = [a for a in (me or {}).get("apps", []) if a["name"] == "mail"]
    check("anna's mail is osada's /mail, not a tab elsewhere", mail and mail[0]["href"] == "/mail" and not mail[0].get("external"), mail)

    # maildot's files, its page told where things are
    page = raw(AN, "GET", "/mail/app/")
    check("maildot's page", page[0] == 200 and 'content="' + cdp.BASE + '/mail/srv"' in page[1] and 'name="maildot-issuer" content="' + cdp.BASE + '"' in page[1], page[1][:600])
    check("... its files", raw(AN, "GET", "/mail/app/app.css")[0] == 200 and raw(AN, "GET", "/mail/app/nothing.js")[0] == 404)

    # the page: maildot in its frame signs in through osada by itself and shows the inbox
    AN.load("/mail")
    check("the mail page with its frame", AN.wait(f"!!{FR}", 15), AN.text()[:300])
    check("maildot signed in, the inbox shown", AN.wait(f"(() => {{ try {{ return [...{FD}.querySelectorAll('.folders a.place')].some(a => a.textContent.includes('inbox')); }} catch (e) {{ return false; }} }})()", 40),
          AN.js(f"(() => {{ try {{ return {FD}.body.innerText.slice(0, 400); }} catch (e) {{ return String(e); }} }})()"))
    check("the frame stayed on osada", AN.js(f"{FR}.contentWindow.location.href").startswith(cdp.BASE + "/mail/app/"), AN.js(f"{FR}.contentWindow.location.href"))
    token = AN.js(f"JSON.parse({FR}.contentWindow.sessionStorage.getItem('maildot.token') || '{{}}').access || ''")
    check("maildot has osada's token", token.count(".") == 2)

    # through /mail/srv as maildot: the session, an upload, a message put in the inbox, its download
    sess = raw(AN, "GET", "/mail/srv/.well-known/jmap", token)
    sj = json.loads(sess[1]) if sess[0] == 200 else {}
    check("the JMAP session through osada", sess[0] == 200 and sj.get("username") == "anna@one.example.org", sess)
    acct = (sj.get("primaryAccounts") or {}).get("urn:ietf:params:jmap:mail", "")
    msg = "From: bob@one.example.org\r\nTo: anna@one.example.org\r\nSubject: through osada\r\nMessage-ID: <t1@one.example.org>\r\nDate: Sun, 06 Dec 2026 12:00:00 +0000\r\n\r\nHello from the test.\r\n"
    up = raw(AN, "POST", f"/mail/srv/jmap/upload/{acct}/", token, msg, "message/rfc822")
    blob = json.loads(up[1]).get("blobId") if up[0] in (200, 201) else None
    check("an upload through osada", blob, up)
    q = raw(AN, "POST", "/mail/srv/jmap/", token, json.dumps({"using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"], "methodCalls": [
        ["Mailbox/query", {"accountId": acct, "filter": {"role": "inbox"}}, "a"]]}))
    inbox = json.loads(q[1])["methodResponses"][0][1]["ids"][0] if q[0] == 200 else None
    imp = raw(AN, "POST", "/mail/srv/jmap/", token, json.dumps({"using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"], "methodCalls": [
        ["Email/import", {"accountId": acct, "emails": {"m": {"blobId": blob, "mailboxIds": {inbox: True}, "keywords": {}}}}, "b"]]}))
    check("a message put in the inbox", imp[0] == 200 and '"created"' in imp[1] and "notCreated\":{\"" not in imp[1], imp)
    dl = (sj.get("downloadUrl") or "").replace("{accountId}", acct).replace("{blobId}", blob or "").replace("{name}", "m.eml").replace("{type}", "message/rfc822")
    path = "/mail/srv" + "/" + dl.split("://", 1)[-1].split("/", 1)[-1]
    got = raw(AN, "GET", path, token)
    check("its download through osada", got[0] == 200 and "Hello from the test." in got[1], (path, got[0], got[1][:200]))
    AN.js(f"[...{FD}.querySelectorAll('button')].find(b => b.textContent === '↻').click()")
    check("maildot shows it", AN.wait(f"[...{FD}.querySelectorAll('.msg')].some(m => m.textContent.includes('through osada'))", 20),
          AN.js(f"{FD}.body.innerText.slice(0, 600)"))

    # Round 54: the keys page. "from a file…" is a button; a wrong passphrase is said (maildot says
    # nothing: osada-look.js marks the row, osada-look.css says it)
    KEYS_SHOTS = os.environ.get("SHOTS", "/var/tmp/r53-shots")
    nav = lambda t: AN.js(f"[...{FD}.querySelectorAll('#topbar nav a')].find(a => a.textContent.trim() === {json.dumps(t)}).click()")
    nav("keys")
    check("maildot's keys page", AN.wait(f"!!{FD}.querySelector('label.btn-link input[type=file]')", 10))
    fb = AN.js(f"(() => {{ const c = getComputedStyle({FD}.querySelector('label.btn-link')); return [c.display, c.borderTopWidth, c.borderTopStyle, c.backgroundColor, c.paddingLeft]; }})()")
    check("x11: 'from a file…' looks like a button (a border, a face, room)", fb[0] in ("inline-block", "block") and fb[1] == "1px" and fb[2] == "solid" and fb[3] not in ("rgba(0, 0, 0, 0)", "transparent") and float(fb[4][:-2]) >= 6, fb)
    # a throwaway key with the passphrase "right horse 1" (made here when $TEST_KEY is not given)
    kf = os.environ.get("TEST_KEY") or D + "/test-anna-sec.asc"
    if not os.path.exists(kf):
        import subprocess, tempfile
        g = tempfile.mkdtemp(prefix="gpg-", dir=D)
        gp = ["gpg", "--homedir", g, "--batch", "--pinentry-mode", "loopback", "--passphrase", "right horse 1"]
        subprocess.run(gp + ["--quick-gen-key", "Anna Test <anna@one.example.org>", "ed25519", "sign,cert", "never"], check=True, capture_output=True)
        fp = [l.split(":")[9] for l in subprocess.run(["gpg", "--homedir", g, "--with-colons", "--list-keys"], capture_output=True, text=True).stdout.splitlines() if l.startswith("fpr")][0]
        subprocess.run(gp + ["--quick-add-key", fp, "cv25519", "encr", "never"], check=True, capture_output=True)
        open(kf, "w").write(subprocess.run(gp + ["--armor", "--export-secret-keys", fp], check=True, capture_output=True, text=True).stdout)
    key = open(kf).read()
    AN.js(f"(() => {{ const t = {FD}.querySelector('textarea.key'); t.value = {json.dumps(key)}; t.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
    AN.js(f"[...{FD}.querySelectorAll('#app button')].find(b => b.textContent.trim() === 'add').click()")
    check("a private key with a passphrase added: locked", AN.wait(f"!!{FD}.querySelector('.unlock input[type=password]')", 10))
    def unlock(pw, enter=False):
        AN.js(f"(() => {{ const i = {FD}.querySelector('.unlock input[type=password]'); i.focus(); i.value = {json.dumps(pw)}; i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
        if enter:
            AN.key("Enter")
        else:
            AN.js(f"{FD}.querySelector('.unlock button').click()")
    unlock("not the passphrase")
    check("a wrong passphrase: the row marked", AN.wait(f"!!{FD}.querySelector('.unlock.osada-wrong')", 5))
    said = AN.js(f"(() => {{ const r = {FD}.querySelector('.unlock.osada-wrong'); const b = r.querySelector('.bad'); return getComputedStyle(b || r, '::after').content; }})()")
    check("... said in words", "wrong passphrase" in (said or ""), said)
    bc = AN.js(f"getComputedStyle({FD}.querySelector('.unlock input[type=password]')).borderTopColor")
    dg = AN.js(f"(() => {{ const d = {FD}.createElement('i'); d.style.color = 'var(--danger)'; {FD}.body.appendChild(d); const c = getComputedStyle(d).color; d.remove(); return c; }})()")
    check("... the field red", bc == dg, (bc, dg))
    check("... the passphrase selected to type again", AN.js(f"(() => {{ const i = {FD}.querySelector('.unlock input[type=password]'); return {FD}.activeElement === i && i.selectionStart === 0 && i.selectionEnd === i.value.length; }})()"))
    AN.screenshot(f"{KEYS_SHOTS}/webmail-keys-wrong.png")
    AN.js(f"(() => {{ const i = {FD}.querySelector('.unlock input[type=password]'); i.value = 'x'; i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
    check("... typing clears it", not AN.js(f"!!{FD}.querySelector('.unlock.osada-wrong')"))
    unlock("not it either", enter=True)
    entered = AN.wait(f"!!{FD}.querySelector('.unlock.osada-wrong')", 5)
    check("... Enter: the same", entered)
    unlock("right horse 1", enter=True)
    check("the right one (Enter): unlocked, nothing said", AN.wait(f"!{FD}.querySelector('.unlock')", 5) and not AN.js(f"!!{FD}.querySelector('.osada-wrong')"))
    nav("mail")
    AN.wait(f"!!{FD}.querySelector('.folders')", 10)

    # Round 53: the webmail in osada's look, followed live (the frame is not reloaded)
    SHOTS = os.environ.get("SHOTS", "/var/tmp/r53-shots")
    os.makedirs(SHOTS, exist_ok=True)
    fv = lambda var: AN.js(f"getComputedStyle({FD}.documentElement).getPropertyValue('{var}').trim()")
    pv = lambda var: AN.js(f"getComputedStyle(document.documentElement).getPropertyValue('{var}').trim()")
    fcls = lambda: AN.js(f"{FD}.documentElement.className")
    page = raw(AN, "GET", "/mail/app/")[1]
    check("maildot's page loads osada's look", 'href="osada-look.css?v=' in page and 'src="osada-look.js?v=' in page and page.index("app.css") < page.index("osada-look.css"), page[:900])
    lc = raw(AN, "GET", "/mail/app/osada-look.css")
    check("... the sheet: modern without the left menu, with maildot's panes", lc[0] == 200 and "html.skin-modern .win" in lc[1] and ".mail-layout" in lc[1] and "var(--sb-w) minmax" not in lc[1], lc[1][:200])
    check("x11 (the default): maildot as it was", "skin-x11" in fcls() and "skin-modern" not in fcls() and "Mono" in AN.js(f"getComputedStyle({FD}.body).fontFamily"), fcls())
    AN.screenshot(f"{SHOTS}/webmail-x11.png")
    check("anna picks modern", api(AN, "PUT", "/api/me/prefs", {"name": "skin", "value": "modern"})[0] == 200)
    AN.js("fetch('/api/me').then(r => r.json()).then(m => OsadaSkin.fromMe(m))")
    check("the frame follows at once: modern", AN.wait(f"{FD}.documentElement.classList.contains('skin-modern')", 10), fcls())
    time.sleep(0.8)
    check("... the same colours as osada's page (night)", fv("--bg") == pv("--bg") == "#0f1217" and fv("--panel") == pv("--panel"), (fv("--bg"), pv("--bg")))
    check("... its font, soft corners", "Inter" in AN.js(f"getComputedStyle({FD}.body).fontFamily") and AN.js(f"getComputedStyle({FD}.querySelector('.win')).borderTopLeftRadius") == "12px")
    check("... no second menu at the left in the frame", AN.js(f"getComputedStyle({FD}.body).display") != "grid")
    nav("keys")
    AN.wait(f"!!{FD}.querySelector('label.btn-link')", 10)
    fb = AN.js(f"(() => {{ const c = getComputedStyle({FD}.querySelector('label.btn-link')), a = getComputedStyle({FD}.querySelector('button.primary')); return [c.borderTopLeftRadius, a.borderTopLeftRadius, c.fontFamily, c.paddingTop, a.paddingTop]; }})()")
    check("modern: 'from a file…' a button like add beside it", fb[0] == fb[1] and fb[0] != "0px" and "Inter" in fb[2] and fb[3] == fb[4], fb)
    AN.screenshot(f"{SHOTS}/webmail-modern-keys.png")
    nav("mail")
    AN.wait(f"!!{FD}.querySelector('.folders')", 10)
    AN.screenshot(f"{SHOTS}/webmail-modern-night.png")
    AN.js("OsadaSkin.setMode('day')")
    check("day in osada: day in the frame", AN.wait(f"{FD}.documentElement.classList.contains('theme-day')", 10), fcls())
    time.sleep(0.8)
    check("... the same day colours", fv("--bg") == pv("--bg") == "#f3f5f8" and fv("--panel") == pv("--panel") == "#ffffff", (fv("--bg"), pv("--bg")))
    AN.screenshot(f"{SHOTS}/webmail-modern-day.png")
    AN.js(f"(() => {{ const m = [...{FD}.querySelectorAll('.msg')].find(m => m.textContent.includes('through osada')); m && m.click(); }})()")
    time.sleep(1)
    AN.screenshot(f"{SHOTS}/webmail-modern-day-reading.png")
    AN.load("/mail")
    check("a new page: modern from the start", AN.wait(f"(() => {{ try {{ return {FD}.documentElement.classList.contains('skin-modern') && !!{FD}.querySelector('.win'); }} catch (e) {{ return false; }} }})()", 40), fcls())
    t = api(AN, "POST", "/api/themes", {"name": "Teal", "base": "modern", "css": "html.skin-modern.theme-night, html.skin-modern.theme-day { --panel: rgb(1, 2, 3); }"})
    check("a theme of anna's over modern", t[0] == 200, t)
    api(AN, "PUT", "/api/me/prefs", {"name": "skin", "value": t[1]["skin"]})
    AN.js("fetch('/api/me').then(r => r.json()).then(m => OsadaSkin.fromMe(m))")
    check("the frame takes the theme's sheet too", AN.wait(f"(() => {{ const l = {FD}.getElementById('osada-theme'); return !!l && l.getAttribute('href').startsWith('/api/themes/') && getComputedStyle({FD}.documentElement).getPropertyValue('--panel').trim() === 'rgb(1, 2, 3)'; }})()", 10), fv("--panel"))
    api(AN, "PUT", "/api/me/prefs", {"name": "skin", "value": "x11"})
    AN.js("fetch('/api/me').then(r => r.json()).then(m => OsadaSkin.fromMe(m))")
    check("back to x11: maildot's own look again", AN.wait(f"!{FD}.documentElement.classList.contains('skin-modern') && !{FD}.getElementById('osada-theme')", 10), fcls())
    check("... day as osada", fv("--bg") == "#ccd2da", fv("--bg"))
    AN.js("OsadaSkin.setMode('night')")

    # refused
    check("no token: 401", raw(AN, "GET", "/mail/srv/.well-known/jmap")[0] == 401)
    check("a made-up token: 401", raw(AN, "GET", "/mail/srv/.well-known/jmap", "a.b.c")[0] == 401)
    check("not JMAP: 404", raw(AN, "GET", "/mail/srv/api/principal", token)[0] == 404)
    BO, ok = signin("bob", UPW); browsers.append(BO); check("bob signed in", ok)
    check("bob's session with anna's token: 401", raw(BO, "GET", "/mail/srv/.well-known/jmap", token)[0] == 401)
    check("admin's session with anna's token: 401", raw(A, "GET", "/mail/srv/.well-known/jmap", token)[0] == 401)
    # Round 52/53: the same token is maildot acting for anna in the module API: nothing until it
    # follows people; then exactly anna's permissions
    def mod(path, body=None):
        r = urllib.request.Request(cdp.BASE + path, method="GET" if body is None else "POST", headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
                                   data=None if body is None else json.dumps(body).encode())
        try:
            with urllib.request.urlopen(r, timeout=15) as f:
                return f.status, json.loads(f.read() or b"null")
        except urllib.error.HTTPError as e:
            return e.code, None
    s, w = mod("/api/module/v1/whoami")
    check("module API: maildot for anna, not following people yet", s == 200 and w["module"] == "app:maildot" and w["mode"] == "for_person" and w["user"]["name"] == "anna" and w["acts_for_person"] is False and w["may"] == [], (s, w))
    check("per-OU delegated permissions are refused now", api(A, "POST", "/api/admin/modules/perms", {"id": "app:maildot", "ou": int(root), "delegated": ["directory-read"]})[0] == 400)
    check("reader for anna at /", api(A, "POST", "/api/admin/grants", {"scope": int(root), "role": "reader", "subject": {"kind": "user", "id": uid["anna"]}})[0] == 200)
    check("... still nothing: maildot does not follow anna", mod("/api/module/v1/whoami")[1]["may"] == [])
    check("maildot acts for the signed-in person", api(A, "POST", "/api/admin/modules/follow", {"id": "app:maildot", "on": True, "cap": []})[0] == 200)
    s, w = mod("/api/module/v1/whoami")
    check("... now exactly anna's: directory-read, from / down", s == 200 and w["acts_for_person"] and w["may"] and all(x["perms"] == ["directory-read"] for x in w["may"]) and w["may"][0]["path"] == "/", (s, w))
    s, us = mod(f"/api/module/v1/users?ou={root}")
    check("maildot reads the users for anna", s == 200 and {"anna", "bob"} <= {u["name"] for u in us["users"]}, (s, us))
    check("... and makes none", mod("/api/module/v1/users", {"name": "eve", "ou": int(root), "password": "a long password 1"})[0] == 403)

    # signed out of osada: the token alone is not enough
    AN.js("fetch('/api/logout', {method: 'POST', headers: {'x-shelf': '1'}})")
    time.sleep(1)
    check("signed out: 401 with the token", raw(AN, "GET", "/mail/srv/.well-known/jmap", token)[0] == 401)

    # nothing went anywhere but osada
    outside = [u for b in browsers for u in b.requests if u.startswith("http") and not u.startswith(cdp.BASE)]
    check("every request to osada itself", not outside, outside[:5])
    errs = [e for b in browsers for e in b.errors if "401" not in e and "404" not in e and not ("400" in e and "modules/perms" in e)]
    check("no page errors", not errs, errs)
finally:
    for b in browsers:
        b.close()
sys.exit(check.done())
