"""Modules' permissions (Rounds 52, 53), run by tests/permissions.sh: the matrix of a module over
the OU tree in admin → permissions (by itself; what comes from above, and where from), a module key
made on the page and used with the module API (only what it was given, only where), the switch
"acts for the signed-in person" with a cap, what it gets for a person OU by OU, the key removed;
and who may not see it.

    python3 -I tests/ui_permissions.py <data dir> <http://127.0.0.1:port>
"""
import json
import os
import sys
import time
import urllib.error
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cdp  # noqa: E402

D, cdp.BASE = sys.argv[1], sys.argv[2]
check = cdp.Check()
pw = dict(l.split(": ", 1) for l in open(D + "/first-admin").read().splitlines())["password"]


def api(b, method, path, body=None):
    js = f"fetch({json.dumps(path)}, {{method: {json.dumps(method)}, headers: {{'content-type': 'application/json', 'x-shelf': '1'}}{', body: ' + json.dumps(json.dumps(body)) if body is not None else ''}}}).then(async r => [r.status, await r.json().catch(() => null)])"
    return b.js(js)


def mod(method, path, key, body=None):
    """The module API as a program calls it: no cookie, no x-shelf."""
    r = urllib.request.Request(cdp.BASE + path, method=method, headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"},
                               data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(r, timeout=15) as f:
            return f.status, json.loads(f.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, (json.loads(e.read() or b"null") if e.headers.get("content-type", "").startswith("application/json") else None)


def until(f, secs=15):
    end = time.time() + secs
    while time.time() < end:
        try:
            v = f()
            if v:
                return v
        except Exception:
            pass
        time.sleep(0.3)
    return False


def signin(name, password):
    b = cdp.Browser()
    b.load("/")
    b.wait("!!document.querySelector('#si-name')")
    b.focus("#si-name"); b.type(name); b.focus("#si-pw"); b.type(password); b.key("Enter")
    return b


def ou(name, parent):
    return {"name": name, "parent": parent, "links": {}, "secrets": None, "tier0": False, "second_factor": False}


M = "module:hr"
browsers = []
try:
    A = signin("admin", pw); browsers.append(A)
    check("admin signed in", A.wait("!!document.querySelector('#nav a[href=\"/admin\"]')", 10))
    p = api(A, "GET", "/api/admin/overview")[1]["placement"]
    node = list(p["nodes"])[0]
    p["ous"].update({"2": ou("EMEA", 1), "3": ou("DE", 2)})
    p["modules"]["hr"] = {"kind": "mail", "title": "HR sync", "node": node, "host": "hr.example.org", "upstream": "tls://127.0.0.1:9"}
    check("OUs /EMEA, /EMEA/DE and the module hr", api(A, "POST", "/api/admin/placement", p)[0] == 200)
    ids = until(lambda: (lambda d: d if "/EMEA/DE" in d else None)({x["path"]: x["id"] for x in api(A, "GET", "/api/admin/overview")[1]["ous"]}))
    check("the OU ids", ids and "/EMEA/DE" in ids, ids)
    for n, where in (("anna", "/EMEA/DE"), ("bob", "/")):
        check(f"user {n}", api(A, "POST", "/api/admin/users", {"name": n, "display": n.title(), "ou": ids[where], "password": "a long password 1"})[0] == 200)
    uid = {u["name"]: u["id"] for u in api(A, "POST", "/api/admin/table/users", {"limit": 50})[1]["rows"]}

    # the page: the module listed, its matrix over the tree
    A.load("/admin/permissions?m=" + M)
    check("the permissions tab", A.wait("!!document.querySelector('#perm-matrix')", 15), A.text()[:300])
    check("the module in the list", A.js(f"!!document.querySelector('.perm-mods a[data-module=\"{M}\"].on')"))
    check("a row per OU", A.js("[...document.querySelectorAll('#perm-matrix tbody tr')].map(r => r.cells[0].textContent).join(',')") == "/,/EMEA,/EMEA/DE,/services",
          A.js("[...document.querySelectorAll('#perm-matrix tbody tr')].map(r => r.cells[0].textContent).join(',')"))
    E = ids["/EMEA"]
    setsel = f"""(() => {{ const tr = document.querySelector('#perm-matrix tr[data-ou="{E}"]');
      const pick = p => {{ const c = tr.querySelector(`input[data-perm="${{p}}"]`); c.checked = true; c.dispatchEvent(new Event('change')); }};
      pick('directory-read'); pick('directory-manage');
      tr.querySelector('.perm-save').click(); }})()"""
    A.js(setsel)
    mx = lambda u="": api(A, "GET", f"/api/admin/modules/matrix?id={M}&user={u}")[1]
    row = lambda m, o: [r for r in m["rows"] if r["ou"] == o][0]
    check("saved at /EMEA", until(lambda: row(mx(), E)["here"] == {"own": ["directory-read", "directory-manage"]}), mx())
    de = row(mx(), ids["/EMEA/DE"])
    check("/EMEA/DE has them from above", sorted(o["perm"] for o in de["own"]) == ["directory-manage", "directory-read"] and all(o["from"] == "/EMEA" for o in de["own"]), de)
    check("/ has nothing", not row(mx(), ids["/"])["own"])
    check("not acting for people yet", mx()["follow"] == {"on": False, "cap": []}, mx()["follow"])
    check("per-OU delegated permissions are refused", api(A, "POST", "/api/admin/modules/perms", {"id": M, "ou": E, "own": [], "delegated": ["directory-read"]})[0] == 400)
    check("the page shows them below, with where from", A.wait(f"(() => {{ const td = document.querySelector('#perm-matrix tr[data-ou=\"{ids['/EMEA/DE']}\"] [data-eff=\"directory-read\"]'); return td && td.textContent === '↓' && td.closest('td').title.includes('/EMEA'); }})()", 10),
          A.js(f"(() => {{ const td = document.querySelector('#perm-matrix tr[data-ou=\"{ids['/EMEA/DE']}\"] [data-eff=\"directory-read\"]'); return td ? td.closest('td').outerHTML.slice(0, 300) : 'none'; }})()"))
    check("cluster-manage only at the root", api(A, "POST", "/api/admin/modules/perms", {"id": M, "ou": E, "own": ["cluster-manage"], "delegated": []})[0] in (400, 403))

    # a key, made on the page
    A.js("document.querySelector('#perm-newkey').previousSibling.value = 'the HR system'; document.querySelector('#perm-newkey').click()")
    key = A.wait("(document.querySelector('#module-key') || {}).textContent || ''", 10)
    check("a key shown once", isinstance(key, str) and key.startswith("osm_"), key)
    s, who = mod("GET", "/api/module/v1/whoami", key)
    check("whoami: the module, by itself, where it may", s == 200 and who["module"] == M and who["mode"] == "own" and sorted(x["path"] for x in who["may"]) == ["/EMEA", "/EMEA/DE"], (s, who))
    s, us = mod("GET", f"/api/module/v1/users?ou={ids['/EMEA/DE']}", key)
    check("it reads the users of /EMEA/DE", s == 200 and [u["name"] for u in us["users"]] == ["anna"], (s, us))
    check("... not of /", mod("GET", f"/api/module/v1/users?ou={ids['/']}", key)[0] == 403)
    s, made = mod("POST", "/api/module/v1/users", key, {"name": "carl", "display": "Carl", "ou": ids["/EMEA/DE"], "password": "a long password 1"})
    check("it makes a user in /EMEA/DE", s == 200 and made["name"] == "carl", (s, made))
    check("... not in /", mod("POST", "/api/module/v1/users", key, {"name": "dora", "ou": ids["/"], "password": "a long password 1"})[0] == 403)
    check("... and sets no password (not given)", mod("POST", "/api/module/v1/users/update", key, {"id": uid["anna"], "password": "another long password"})[0] == 403)
    check("a made-up key: 401", mod("GET", "/api/module/v1/whoami", "osm_" + "0" * 64)[0] == 401)
    check("no key: 401", mod("GET", "/api/module/v1/whoami", "")[0] == 401)

    # acting for a person: off, nothing; then on, exactly anna's, minus the cap
    check("user-admin for anna in /EMEA/DE", api(A, "POST", "/api/admin/grants", {"scope": ids["/EMEA/DE"], "role": "user-admin", "subject": {"kind": "user", "id": uid["anna"]}})[0] == 200)
    A.load("/admin/permissions?m=" + M)
    A.wait("!!document.querySelector('#perm-user')", 10)
    A.js("document.querySelector('#perm-user').value = 'anna'; document.querySelector('#perm-follow').click()")
    gets = lambda o: f"(document.querySelector('#perm-person tr[data-ou=\"{o}\"] [data-gets]') || {{}}).textContent"
    check("for anna, off: she has user-admin in /EMEA/DE, the module gets nothing", A.wait(gets(ids['/EMEA/DE']) + " === '– (does not act for people)'", 10), A.js(gets(ids['/EMEA/DE'])))
    check("for anna: nothing while it does not follow her", until(lambda: row(mx("anna"), ids["/EMEA/DE"])["for_user"]["may"] == []))
    A.js("document.querySelector('#perm-acts').checked = true; document.querySelector('#perm-cap input[data-cap=\"password-set\"], .perm-cap input[data-cap=\"password-set\"]').checked = true; document.querySelector('#perm-follow-save').click()")
    check("acts for the person, cap password-set", until(lambda: mx()["follow"] == {"on": True, "cap": ["password-set"]}), mx()["follow"])
    r = row(mx("anna"), ids["/EMEA/DE"])["for_user"]
    check("for anna in /EMEA/DE: hers minus the cap", r["user_has"] == ["directory-read", "directory-manage", "password-set", "account-lock"] and r["may"] == ["directory-read", "directory-manage", "account-lock"], r)
    check("... and nothing in /EMEA, where she has nothing", row(mx("anna"), E)["for_user"]["may"] == [])
    A.load(f"/admin/permissions?m={M}&user=anna")
    check("the page: follows anna, minus the cap", A.wait(gets(ids['/EMEA/DE']) + " === 'directory-read, directory-manage, account-lock (follows anna, minus password-set)'", 10), A.js(gets(ids['/EMEA/DE'])))
    check("the page: what anna has", A.js(f"document.querySelector('#perm-person tr[data-ou=\"{ids['/EMEA/DE']}\"] [data-has]').textContent") == "directory-read, directory-manage, password-set, account-lock")
    check("the page: the switch shown on", A.js("document.querySelector('#perm-acts').checked && document.querySelector('#perm-follow-now').textContent.includes('minus password-set')"))
    check("saving own permissions leaves the switch alone", api(A, "POST", "/api/admin/modules/perms", {"id": M, "ou": E, "own": ["directory-read", "directory-manage"]})[0] == 200 and mx()["follow"]["on"])

    # who may not
    B = signin("bob", "a long password 1"); browsers.append(B)
    B.wait("!!document.querySelector('#who a, #who span')", 10)
    r = api(B, "GET", "/api/admin/modules")
    check("bob (no role): no modules", r[0] == 403, r)
    r = api(B, "POST", "/api/admin/modules/perms", {"id": M, "ou": E, "own": ["directory-read"]})
    check("bob: nothing to give", r[0] == 403, r)

    # the key removed on the page
    A.load("/admin/permissions?m=" + M)
    A.wait("[...document.querySelectorAll('.perm-keys button')].some(b => b.textContent === 'remove')", 10)
    A.js("[...document.querySelectorAll('.perm-keys button')].find(b => b.textContent === 'remove').click()")
    check("the key no longer works", until(lambda: mod("GET", "/api/module/v1/whoami", key)[0] == 401))

    # all of it in the admin log
    lq = api(A, "POST", "/api/admin/logs/query", {"kind": "admin", "conds": [], "limit": 200})
    events = [l["event"].get("event") for l in (lq[1] or {}).get("lines", [])]
    check("the admin log: permissions set, key made and removed, carl made by the module",
          {"module_permissions_set", "module_follow_set", "module_key_made", "module_key_dropped"} <= set(events)
          and any(l["event"].get("event") == "user_created" and l["event"].get("module") == M for l in lq[1]["lines"]), sorted(set(events)))
    errs = [e for b in browsers for e in b.errors if "401" not in e and "403" not in e and "400" not in e]
    check("no page errors", not errs, errs)
finally:
    for b in browsers:
        b.close()
sys.exit(check.done())
