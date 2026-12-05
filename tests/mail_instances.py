"""Two mail instances (Round 18), run by tests/mail-instances.sh: mail-a (a Stalwart on the node
mail-a) and mail-b (one on mail-b); / has mail-a's node as its mail master, /emea mail-b's. A new
mailbox goes to the instance of its OU's master and is noted on it; each instance's Stalwart gets
only its own accounts; the mail tab picks the instance; a mailbox is not moved away from its mail;
an account of Stalwart's own is adopted on the instance that has it; removal with the mail on
the right one; two instances on one node are refused.

    python3 -I tests/mail_instances.py <work dir> <http://127.0.0.1:port>
"""
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

W, cdp.BASE = sys.argv[1], sys.argv[2]
check = cdp.Check()
pw = dict(l.split(": ", 1) for l in open(W + "/a/node/first-admin").read().splitlines())["password"]


def api(b, method, path, body=None):
    js = f"fetch({json.dumps(path)}, {{method: {json.dumps(method)}, headers: {{'content-type': 'application/json', 'x-shelf': '1'}}{', body: ' + json.dumps(json.dumps(body)) if body is not None else ''}}}).then(async r => [r.status, await r.json().catch(() => null)])"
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


b = cdp.Browser()
try:
    b.load("/")
    b.wait("!!document.querySelector('#si-name')")
    b.focus("#si-name"); b.type("admin"); b.focus("#si-pw"); b.type(pw); b.key("Enter")
    check("signed in", b.wait("!!document.querySelector('#nav a[href=\"/admin\"]')", 10))
    ov = api(b, "GET", "/api/admin/overview")[1]
    p = ov["placement"]
    ids = {(n.get("name") or i): i for i, n in p["nodes"].items()}
    check("both nodes", until(lambda: len((api(b, "GET", "/api/admin/overview")[1]["placement"]["nodes"])) == 2), p["nodes"])
    p = api(b, "GET", "/api/admin/overview")[1]["placement"]
    ids = {(n.get("name") or i): i for i, n in p["nodes"].items()}
    na, nb = ids.get("mail-a"), ids.get("mail-b")
    check("the nodes by name", na and nb, ids)
    # the OU /emea, the masters for mail, two instances
    root = [k for k, o in p["ous"].items() if o.get("parent") is None][0]
    emea = str(max(int(k) for k in p["ous"]) + 1)
    p["ous"][emea] = {"name": "emea", "parent": int(root), "links": {}, "secrets": None, "tier0": False, "second_factor": False}
    p["ous"][root]["links"]["mail"] = {"node": na, "enforced": False}
    p["ous"][emea]["links"]["mail"] = {"node": nb, "enforced": False}
    p["modules"]["mail-a"] = {"kind": "mail", "title": "Mail A", "node": na, "host": "mail-a.example.org", "upstream": "tls://127.0.0.1:8443"}
    p["modules"]["mail-b"] = {"kind": "mail", "title": "Mail B", "node": nb, "host": "mail-b.example.org", "upstream": "tls://127.0.0.1:8443"}
    r = api(b, "POST", "/api/admin/placement", p)
    check("two instances, /emea's master mail-b", r[0] == 200, r)
    q = json.loads(json.dumps(p))
    q["modules"]["mail-a2"] = {"kind": "mail", "title": "Mail A2", "node": na, "host": "mail-a2.example.org", "upstream": "tls://127.0.0.1:8444"}
    r = api(b, "POST", "/api/admin/placement", q)
    check("a second instance on mail-a is refused", r[0] != 200 and "one Stalwart a node" in json.dumps(r[1]), r)

    for n, ou in [("anna", int(root)), ("bob", int(emea)), ("carl", int(emea))]:
        # a new OU's directory is made within seconds of saving it
        r = until(lambda: (lambda x: x if x[0] == 200 else None)(api(b, "POST", "/api/admin/users", {"name": n, "display": n.title(), "ou": ou, "password": "a long password 1"})), 30)
        check(f"user {n}", r and r[0] == 200, r)
    uid = {u["name"]: u["id"] for u in api(b, "POST", "/api/admin/table/users", {"limit": 50})[1]["rows"]}
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mail_settings", "settings": {"template": "{user}@{user}.example.org", "make_domains": True, "quota": None, "auto": False}})
    check("the settings of new mailboxes", r[0] == 200, r)

    def state(inst):
        r = api(b, "GET", "/api/admin/mail?instance=" + inst)
        return r[1] if r[0] == 200 else {}

    def emails(inst):
        return sorted(a["email"] for a in (state(inst).get("result") or {}).get("accounts", []))

    check("mail-a answers", until(lambda: state("mail-a").get("result") is not None), state("mail-a"))
    check("mail-b answers (over the link)", until(lambda: state("mail-b").get("result") is not None, 40), state("mail-b"))
    by_ou = (state("mail-a").get("result") or {}).get("instance_by_ou", {})
    check("new mailboxes by OU: / → mail-a, /emea → mail-b", by_ou.get("/") == "mail-a" and by_ou.get("/emea") == "mail-b", by_ou)

    for n in ["anna", "bob"]:
        r = api(b, "POST", "/api/admin/mail/action", {"op": "mailbox_set", "user": uid[n]})
        check(f"{n}'s mailbox", r[0] == 200 and not r[1].get("error"), r)
    mb = lambda n: api(b, "GET", f"/api/admin/users/{uid[n]}")[1]["user"].get("mailbox") or {}
    check("anna's is on mail-a", mb("anna").get("instance") == "mail-a", mb("anna"))
    check("bob's is on mail-b", mb("bob").get("instance") == "mail-b", mb("bob"))
    check("mail-a's Stalwart has anna only", until(lambda: emails("mail-a") == ["anna@anna.example.org"]), emails("mail-a"))
    check("mail-b's Stalwart has bob only", until(lambda: emails("mail-b") == ["bob@bob.example.org"]), emails("mail-b"))
    sb = state("mail-b")
    check("mail-b's tab: bob is osada's", any(a["email"] == "bob@bob.example.org" and a.get("managed") for a in sb["result"]["accounts"]), sb)
    check("mail-a's tab: no pending bob", not any(x["address"] == "bob@bob.example.org" for x in state("mail-a")["result"]["pending"]), state("mail-a")["result"]["pending"])
    check("the user card asks bob's instance", api(b, "GET", f"/api/admin/mail?user={uid['bob']}")[1]["instance"]["name"] == "mail-b")

    # moving bob's mailbox away from its mail: refused
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mailbox_set", "user": uid["bob"], "instance": "mail-a"})
    check("moving a mailbox from its mail is refused", r[0] == 400 and "not built yet" in json.dumps(r[1]), r)

    # an account of mail-a's Stalwart's own, adopted for carl (of /emea): it stays on mail-a
    r = api(b, "POST", "/api/admin/mail/action", {"op": "domain_add", "name": "example.net", "instance": "mail-a"})
    check("a domain on mail-a", r[0] == 200, r)
    dom = [d for d in state("mail-a")["result"]["domains"] if d["name"] == "example.net"]
    check("mail-a has example.net, mail-b not", dom and not any(d["name"] == "example.net" for d in state("mail-b")["result"]["domains"]))
    # the account made in Stalwart A directly (not osada's): through the node's own management call is not offered,
    # so a mailbox for carl on mail-a by the API, then osada lets go of it, then carl adopts it without naming the instance
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mailbox_set", "user": uid["carl"], "address": "carl@example.net", "instance": "mail-a"})
    check("carl's mailbox on mail-a, asked for", r[0] == 200 and mb("carl").get("instance") == "mail-a", r)
    check("in mail-a's Stalwart", until(lambda: "carl@example.net" in emails("mail-a")), emails("mail-a"))
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mailbox_remove", "user": uid["carl"]})
    check("osada lets go of it (the account stays)", r[0] == 200 and "carl@example.net" in emails("mail-a"), r)
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mailbox_set", "user": uid["carl"], "address": "carl@example.net"})
    check("adopted again without an instance: on mail-a, where its account is", r[0] == 200 and mb("carl").get("instance") == "mail-a", (r, mb("carl")))
    check("nothing made on mail-b for it", "carl@example.net" not in emails("mail-b"), emails("mail-b"))

    # the mail tab: the picker, the other instance
    b.load("/admin/mail")
    check("the instance picker", b.wait("[...document.querySelectorAll('select')].some(s => [...s.options].map(o => o.value).join() === 'mail-a,mail-b')", 15), b.text())
    b.js("(() => { const s = [...document.querySelectorAll('select')].find(s => [...s.options].map(o => o.value).join() === 'mail-a,mail-b'); s.value = 'mail-b'; s.dispatchEvent(new Event('change')); })()")
    check("mail-b's mailboxes on the page", b.wait("[...document.querySelectorAll('table.grid td')].some(t => t.textContent === 'bob@bob.example.org')", 15), b.text())
    check("anna not among them", not b.js("[...document.querySelectorAll('table.grid td')].some(t => t.textContent === 'anna@anna.example.org')"))
    check("where new mailboxes go, by OU", "/emea → mail-b" in b.text().replace("\n", " ") or "/emea" in b.text(), b.text())

    # bob's removed with his mail: gone from mail-b
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mailbox_remove", "user": uid["bob"], "delete": True})
    check("bob's mailbox removed with its mail", r[0] == 200, r)
    check("gone from mail-b's Stalwart", until(lambda: "bob@bob.example.org" not in emails("mail-b")), emails("mail-b"))
    check("mail-a untouched", "anna@anna.example.org" in emails("mail-a"))
    r = api(b, "POST", "/api/admin/mail/action", {"op": "reconcile"})
    check("a reconcile over both, no errors", r[0] == 200 and not r[1].get("errors"), r)

    # Stalwart's own logs (maillog.rs): basic on both instances, their lines at the logs authority
    import base64, imaplib, ssl, urllib.request
    cred = base64.b64encode(open(os.environ.get("T", "/root/t-sw") + "/cred", "rb").read().strip()).decode()

    def sw(base, calls):
        hdr = {"Authorization": "Basic " + cred}
        s = json.load(urllib.request.urlopen(urllib.request.Request(base + "/jmap/session", headers=hdr)))
        acct = s["primaryAccounts"]["urn:stalwart:jmap"]
        body = {"using": ["urn:ietf:params:jmap:core", "urn:stalwart:jmap"], "methodCalls": [[m, {**a, "accountId": acct}, str(i)] for i, (m, a) in enumerate(calls)]}
        req = urllib.request.Request(base + "/jmap/", data=json.dumps(body).encode(), headers={**hdr, "Content-Type": "application/json"})
        return json.load(urllib.request.urlopen(req))["methodResponses"]

    # Stalwart's reload looks Pyzor's server up: no DNS in the test's namespaces
    for base in ("http://127.0.0.1:8080", "http://10.77.0.2:8080"):
        sw(base, [["x:SpamPyzor/set", {"update": {"singleton": {"enable": False}}}]])
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mail_log", "level": "loud"})
    check("a level that is none is refused", r[0] == 400, r)
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mail_log", "level": "basic", "days": 30})
    check("mail logs: basic, 30 days", r[0] == 200, r)
    st = state("mail-a")["result"]
    check("kept with the mail settings", st["settings"].get("log") == {"level": "basic", "days": 30} and st["settings"]["template"] == "{user}@{user}.example.org", st["settings"])
    for inst in ("mail-a", "mail-b"):
        ev = until(lambda: (lambda e: e if e.get("ok") and e.get("level") == "basic" else None)(state(inst)["result"].get("events") or {}), 40)
        check(f"{inst}'s Stalwart posts basic", ev, state(inst)["result"].get("events"))
    hooks = sw("http://10.77.0.2:8080", [["x:WebHook/get", {}]])[0][1]["list"]
    check("mail-b's webhook: signed, the basic events only", len(hooks) == 1 and hooks[0]["eventsPolicy"] == "include" and "auth.success" in hooks[0]["events"] and "imap.fetch" not in hooks[0]["events"], [(h["url"], h["eventsPolicy"], len(h["events"])) for h in hooks])
    r = api(b, "POST", "/api/admin/mail/action", {"op": "mail_settings", "settings": {"template": "{user}@{user}.example.org", "make_domains": True, "quota": None, "auto": False}})
    check("the mailbox settings saved again keep the mail logs", r[0] == 200 and state("mail-a")["result"]["settings"].get("log", {}).get("level") == "basic", state("mail-a")["result"]["settings"])
    # a change in mail-b's Stalwart, a failed IMAP sign-in on mail-a's
    r = api(b, "POST", "/api/admin/mail/action", {"op": "domain_add", "name": "logs.example.com", "instance": "mail-b"})
    check("a domain on mail-b", r[0] == 200, r)
    ctx = ssl.create_default_context(); ctx.check_hostname = False; ctx.verify_mode = ssl.CERT_NONE
    try:
        imaplib.IMAP4_SSL("127.0.0.1", 993, ssl_context=ctx).login("nobody@example.net", "wrong password")
    except Exception:
        pass

    def ql(q):
        now = int(time.time() * 1000)
        r = api(b, "POST", "/api/admin/logs/ql", {"q": q, "from": now - 3600_000, "to": now + 5000})
        return r[1]["rows"] if r[0] == 200 else None
    rows = until(lambda: ql('dataset = mail_auth | filter event = "admin" | filter method = "x:Domain/set" | fields _node, method'), 40)
    check("mail-b's Stalwart change at the authority", rows and rows[0][0] == "mail-b", rows)
    rows = until(lambda: ql('dataset = mail_auth | filter protocol = "imaps" | filter event != "sign_in" | fields _node, event, addr'), 40)
    check("the failed IMAP sign-in at the authority", rows and rows[0][0] == "mail-a" and rows[0][2] == "127.0.0.1", rows)
    check("no message lines at basic", ql("dataset = mail_msg | fields event") == [])
    r = api(b, "GET", "/api/admin/logs/info")
    check("the datasets are known", r[0] == 200 and all(d in r[1]["datasets"] for d in ("mail_auth", "mail_msg", "mail_access")), r[0])

    # the mail tab: the box, its state
    b.load("/admin/mail")
    check("the mail logs box", b.wait("[...document.querySelectorAll('.titlebar')].some(t => t.textContent.startsWith('mail logs'))", 15), b.text())
    check("it tells what Stalwart sends", b.wait("document.body.textContent.includes('Stalwart sends basic')", 10), b.text())
    b.js("(() => { const s = [...document.querySelectorAll('select')].find(s => [...s.options].map(o => o.value).join() === 'off,basic,mail,trace'); s.value = 'off'; s.dispatchEvent(new Event('change')); [...document.querySelectorAll('button')].filter(x => x.textContent === 'save').pop().click(); })()")
    check("off from the page", until(lambda: (state("mail-a")["result"]["settings"].get("log") or {"level": "off"}).get("level") == "off", 10), state("mail-a")["result"]["settings"])
    for inst, base in (("mail-a", "http://127.0.0.1:8080"), ("mail-b", "http://10.77.0.2:8080")):
        check(f"{inst}'s webhook gone", until(lambda: (state(inst)["result"].get("events") or {}).get("level") == "off" and not sw(base, [["x:WebHook/get", {}]])[0][1]["list"], 40), state(inst)["result"].get("events"))
finally:
    b.close()
sys.exit(check.done())
