"""The calendar (Round 44), run by tests/calendar.sh: a drop-in home, its mail instance a real
Stalwart; anna and bob of /, carol of /two (another domain: another tenant). Status and working
hours (set on the page, seen by others); an event made on the page with people included by name
and by OU, its show-as, reminder, place; the invitation answered on the page and by the API, the
organiser's copy following; availability (busy times, never titles; hours and status); "not
available"; repeats: one skipped, one changed, the series changed; calendars: made, shared, hidden;
deleting; the views.

    python3 -I tests/calendar.py <http://127.0.0.1:port> <work dir> <Stalwart admin user:password file>
"""
import base64
import json
import os
import sys
import time
import urllib.error
import urllib.request
from datetime import date, timedelta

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


# Stalwart's own: two domains, three accounts with the test password; no Pyzor (no DNS here)
mcall("x:SpamPyzor/set", {"update": {"singleton": {"enable": False}}})
dom = {d: mcall("x:Domain/set", {"create": {"d": {"name": d}}})["created"]["d"]["id"] for d in ("one.example.org", "two.example.org")}
WHO = {"anna": "one.example.org", "bob": "one.example.org", "carol": "two.example.org"}
for n, d in WHO.items():
    made = mcall("x:Account/set", {"create": {"a": {"@type": "User", "name": n, "domainId": dom[d]}}})["created"]["a"]["id"]
    u = mcall("x:Account/set", {"update": {made: {"credentials": {"0": {"@type": "Password", "secret": PW}}}}})
    check(f"Stalwart: {n}@{d}", made in (u.get("updated") or {}), u)
EM = {n: f"{n}@{d}" for n, d in WHO.items()}

browsers = []
try:
    A, ok = signin("admin", admin_pw)
    browsers.append(A)
    check("admin signed in", ok)
    p = api(A, "GET", "/api/admin/overview")[1]["placement"]
    home = list(p["nodes"])[0]
    root = [k for k, o in p["ous"].items() if o.get("parent") is None][0]
    two = str(max(int(k) for k in p["ous"]) + 1)
    p["ous"][two] = {"name": "two", "parent": int(root), "links": {}, "secrets": None, "tier0": False, "second_factor": False}
    p["ous"][root]["links"]["mail"] = {"node": home, "enforced": False}
    p["modules"]["mail"] = {"kind": "mail", "title": "Mail", "node": home, "host": "mail.example.org", "upstream": "tls://127.0.0.1:8443"}
    r = api(A, "POST", "/api/admin/placement", p)
    check("the mail instance and the OU /two", r[0] == 200, r)
    for n, ou in (("anna", root), ("bob", root), ("carol", two)):
        r = until(lambda: (lambda x: x if x[0] == 200 else None)(api(A, "POST", "/api/admin/users", {"name": n, "display": n.title(), "ou": int(ou), "password": UPW})), 30)
        check(f"user {n}", r and r[0] == 200, r)
    uid = {u["name"]: u["id"] for u in api(A, "POST", "/api/admin/table/users", {"limit": 50})[1]["rows"]}
    r = api(A, "POST", "/api/admin/mail/action", {"op": "mail_settings", "settings": {"template": "{user}@one.example.org", "make_domains": False, "quota": None, "auto": False}})
    check("mail settings", r[0] == 200, r)
    check("the mail instance answers", until(lambda: api(A, "GET", "/api/admin/mail?instance=mail")[1].get("result") is not None, 30))
    for n in WHO:
        r = api(A, "POST", "/api/admin/mail/action", {"op": "mailbox_set", "user": uid[n], "address": EM[n]})
        check(f"{n}'s mailbox, on the instance", r[0] == 200 and (r[1] or {}).get("mailbox", {}).get("address") == EM[n] and r[1]["mailbox"].get("instance") == "mail", r)

    AN, ok = signin("anna", UPW); browsers.append(AN); check("anna signed in", ok)
    BO, ok = signin("bob", UPW); browsers.append(BO); check("bob signed in", ok)
    CA, ok = signin("carol", UPW); browsers.append(CA); check("carol signed in", ok)

    today = date.today()
    day = today + timedelta(days=(1 - today.weekday()) % 7 or 7)        # the next Tuesday
    nxt = day + timedelta(days=1)

    def events(b, frm, to):
        r = api(b, "GET", f"/api/pim/calendar?from={frm}T00:00:00Z&to={to}T00:00:00Z")
        return r[1] if r[0] == 200 else {"error": r}

    def titled(b, title, frm=None, to=None):
        return [e for e in events(b, frm or day - timedelta(days=1), to or nxt + timedelta(days=1)).get("events", []) if e.get("title") == title]

    # ---- the page, status, working hours ----
    AN.load("/calendar")
    check("anna: the week drawn", AN.wait("!!document.querySelector('.cal-tg .cal-col')", 15), AN.text()[:400])
    check("... her status", AN.wait("!!document.querySelector('#cal-my-status')", 10))
    check("... the people of both OUs", AN.wait(f"['{EM['bob']}', '{EM['carol']}'].every(e => document.querySelector(`#cal-people [data-email=\"${{e}}\"]`))", 15), AN.text('#cal-people'))
    check("... carol's OU", "/two" in AN.text('#cal-people'), AN.text('#cal-people'))
    AN.js("(() => { const s = document.querySelector('#cal-status'); s.value = 'away'; s.dispatchEvent(new Event('change')); })()")
    AN.focus('#cal-status-note'); AN.type('at the dentist')
    AN.js("document.querySelector('#cal-status-set').click()")
    check("anna sets herself away", AN.wait("document.querySelector('#cal-my-status').textContent === 'away'", 10), AN.text('#cal-status-box'))
    an = [x for x in api(BO, "GET", "/api/pim/people")[1]["people"] if x["name"] == "anna"]
    check("bob sees anna away, her note too", an and (an[0].get("presence") or {}).get("status") == "away" and an[0]["presence"].get("note") == "at the dentist", an)
    BO.load("/calendar")
    check("... on his page", BO.wait(f"(document.querySelector('#cal-people [data-email=\"{EM['anna']}\"]') || {{}}).textContent.includes('away')", 15), BO.text('#cal-people'))
    r = api(AN, "POST", "/api/pim/presence", {"status": "sleeping"})
    check("a status that is none: refused", r[0] == 400, r)
    AN.js("document.querySelector('#cal-hours').click()")
    check("the working hours dialog", AN.wait("!!document.querySelector('#cal-hours-save')", 5))
    AN.js("""(() => { const r = d => document.querySelector(`.cal-hours-row[data-day="${d}"]`);
      r('fr').querySelector('input[type=checkbox]').checked = false;
      const t = r('mo').querySelectorAll('input[type=time]');
      [['08:00', 0], ['12:00', 1], ['13:00', 2], ['16:00', 3]].forEach(([v, i]) => { t[i].value = v; });
      const tz = document.querySelector('#cal-hours-tz'); tz.value = 'Europe/Berlin'; tz.dispatchEvent(new Event('change'));
      document.querySelector('#cal-hours-save').click(); })()""")
    hrs = until(lambda: (lambda x: x if (x or {}).get("days", {}).get("mo") == [["08:00", "12:00"], ["13:00", "16:00"]] else None)(api(AN, "GET", "/api/pim/presence")[1].get("hours")), 10)
    check("anna's working hours saved: Monday with a break", hrs, api(AN, "GET", "/api/pim/presence"))
    check("... Friday off, Tuesday 9 to 5, City's time", hrs and "fr" not in hrs["days"] and hrs["days"].get("tu") == [["09:00", "17:00"]] and hrs["tz"] == "Europe/Berlin", hrs)
    check("... the side tells them", AN.wait("document.querySelector('#cal-hours-text').textContent.includes('08:00–12:00')", 5), AN.text('#cal-hours-text'))
    r = api(AN, "POST", "/api/pim/presence", {"hours": {"tz": "UTC", "days": {"mo": [["17:00", "09:00"]]}}})
    check("hours that end before they start: refused", r[0] == 400, r)

    # ---- an event with people, made on the page ----
    AN.js("document.querySelector('#cal-new').click()")
    check("the new event dialog", AN.wait("!!document.querySelector('#cal-ev-title')", 5))
    AN.focus('#cal-ev-title'); AN.type('Planning')
    AN.js(f"""(() => {{ const s = (id, v) => {{ const x = document.getElementById(id); x.value = v; x.dispatchEvent(new Event('change')); }};
      s('cal-ev-date', '{day}'); s('cal-ev-time', '10:00'); s('cal-ev-end-time', '11:30'); s('cal-ev-show', 'tentative'); s('cal-ev-remind', '15');
      document.getElementById('cal-ev-where').value = 'room 4'; }})()""")
    AN.focus('#cal-people-in'); AN.type('bo')
    check("suggestions: bob, by name", AN.wait(f"!!document.querySelector('#cal-sugg .cal-sugg-item[data-email=\"{EM['bob']}\"]')", 5), AN.text('#cal-sugg'))
    AN.key('Enter')
    AN.focus('#cal-people-in'); AN.type('/two'); AN.key('Enter')
    # (a "." typed by cdp.py is the key Delete: the address set as pasted)
    AN.focus('#cal-people-in'); AN.js("(() => { const i = document.querySelector('#cal-people-in'); i.value = 'zed@example.com'; i.dispatchEvent(new Event('input')); })()")
    check("... an address not in osada offered as outside", AN.wait("(document.querySelector('#cal-sugg') || {}).textContent.includes('outside osada')", 5), AN.text('#cal-sugg'))
    AN.key('Enter')
    check("three included: bob, carol (the OU /two), an outside address", AN.wait("document.querySelectorAll('#cal-chosen .cal-person').length === 3", 5), AN.text('#cal-chosen'))
    check("... the outside one marked", 'outside osada' in AN.text('#cal-chosen'), AN.text('#cal-chosen'))
    AN.js("document.querySelector('#cal-chosen .cal-person[data-email=\"zed@example.com\"] .x').click()")
    check("availability: anna, bob, carol", AN.wait("document.querySelectorAll('.cal-avail .cal-av-row[data-email]').length === 3", 10), AN.text('.cal-avail'))
    check("... the event's time marked", AN.wait("document.querySelectorAll('.cal-avail .cal-av-slot').length === 3", 5))
    AN.js("document.querySelector('#cal-ev-save').click()")
    check("saved", AN.wait("!document.querySelector('#cal-ev-title')", 15), AN.text('#status'))
    e = until(lambda: titled(AN, "Planning"), 10)
    e = e[0] if e else {}
    check("kept: tentative, 1.5 hours, room 4, a reminder 15 minutes before", e.get("status") == "tentative" and e.get("freeBusyStatus") == "busy" and e.get("start") == f"{day}T10:00:00"
          and e.get("duration") in ("PT1H30M", "PT90M") and "room 4" in json.dumps(e.get("locations")) and "-PT15M" in json.dumps(e.get("alerts")), e)
    parts = lambda ev: {x.get("calendarAddress", "").replace("mailto:", ""): x.get("participationStatus") for x in (ev.get("participants") or {}).values()}
    check("... anna's, bob and carol asked", parts(e) == {EM["anna"]: "accepted", EM["bob"]: "needs-action", EM["carol"]: "needs-action"}, parts(e))

    # ---- the answers ----
    check("bob has the invitation", until(lambda: titled(BO, "Planning"), 20))
    BO.load("/calendar")
    check("bob's page: the invitation to answer", BO.wait("!!document.querySelector('#cal-invites [data-answer=\"accepted\"]')", 15), BO.text('.cal-side')[:500])
    BO.js("document.querySelector('#cal-invites [data-answer=\"accepted\"]').click()")
    check("bob accepts: anna's copy says so", until(lambda: parts(titled(AN, "Planning")[0]).get(EM["bob"]) == "accepted", 20), parts(titled(AN, "Planning")[0]))
    ce = until(lambda: titled(CA, "Planning"), 20)
    check("carol (of /two, another domain) has it", ce, events(CA, day, nxt))
    r = api(CA, "POST", "/api/pim/calendar/event/reply", {"id": (ce[0].get("baseEventId") or ce[0]["id"]) if ce else "x", "answer": "declined"})
    check("carol declines", r[0] == 200, r)
    check("... anna's copy says so", until(lambda: parts(titled(AN, "Planning")[0]).get(EM["carol"]) == "declined", 20), parts(titled(AN, "Planning")[0]))
    r = api(CA, "POST", "/api/pim/calendar/event/reply", {"id": ce[0]["id"] if ce else "x", "answer": "maybe"})
    check("an answer that is none: refused", r[0] == 400, r)

    # ---- availability ----
    r = api(AN, "POST", "/api/pim/availability", {"emails": [EM["bob"], EM["anna"], "nobody@example.com"], "from": f"{day}T00:00:00Z", "to": f"{nxt}T00:00:00Z"})
    by = {x["email"]: x for x in (r[1] or {}).get("people", [])}
    check("availability: bob busy then (tentative, as the event shows)", any(b["show"] == "tentative" for b in by.get(EM["bob"], {}).get("busy", [])), by.get(EM["bob"]))
    check("... no titles", "Planning" not in json.dumps(r[1]))
    check("... anna's hours and status with it", (by.get(EM["anna"], {}).get("hours") or {}).get("tz") == "Europe/Berlin" and (by[EM["anna"]].get("presence") or {}).get("status") == "away", by.get(EM["anna"]))
    check("... someone outside osada: not known", by.get("nobody@example.com", {}).get("known") is False, by.get("nobody@example.com"))

    # ---- show as ----
    cals = events(AN, day, nxt).get("calendars", [])
    cal = cals[0]["id"] if cals else "x"
    for title, show, start in (("Off sick", "unavailable", "14:00"), ("Gym", "free", "18:00"), ("Review", "busy", "16:00")):
        r = api(AN, "POST", "/api/pim/calendar/event", {"calendar": cal, "title": title, "start": f"{day}T{start}:00", "duration": "PT1H", "time_zone": "Europe/Berlin", "show": show})
        check(f"an event shown as {show}", r[0] == 200, r)
    k = (titled(AN, "Off sick") or [{}])[0]
    check("not available: busy with the keyword", k.get("freeBusyStatus") == "busy" and (k.get("keywords") or {}).get("not available") is True, k)
    k = (titled(AN, "Gym") or [{}])[0]
    check("free: freeBusyStatus free", k.get("freeBusyStatus") == "free", k)
    r = api(BO, "POST", "/api/pim/availability", {"emails": [EM["anna"]], "from": f"{day}T00:00:00Z", "to": f"{nxt}T00:00:00Z"})
    shows = sorted(b["show"] for b in r[1]["people"][0].get("busy", []))
    check("anna's day as bob sees it: tentative, not available, busy; free not at all", shows == ["busy", "tentative", "unavailable"], shows)
    r = api(AN, "POST", "/api/pim/calendar/event", {"calendar": cal, "title": "x", "start": f"{day}T14:00:00", "duration": "PT1H", "show": "maybe"})
    check("a show-as that is none: refused", r[0] == 400, r)

    # ---- repeats ----
    mon = today + timedelta(days=(0 - today.weekday()) % 7 or 7)
    end = mon + timedelta(days=28)
    r = api(AN, "POST", "/api/pim/calendar/event", {"calendar": cal, "title": "Standup", "start": f"{mon}T09:00:00", "duration": "PT15M", "time_zone": "Europe/Berlin",
                                                     "repeat": {"freq": "weekly", "by_day": ["mo", "we"], "count": 6}, "alert_min": 5})
    check("a repeating event: Mondays and Wednesdays, 6 times", r[0] == 200, r)
    st = lambda: sorted([x for x in events(AN, mon, end).get("events", []) if x.get("title", "").startswith("Standup") or x.get("title") == "Daily standup"], key=lambda x: x["start"])
    inst = st()
    check("... 6 of them", len(inst) == 6 and inst[1]["start"].startswith(str(mon + timedelta(days=2))), [x["start"] for x in inst])
    series = inst[0].get("baseEventId") or inst[0]["id"] if inst else "x"
    rid1, rid2 = (inst[1].get("recurrenceId"), inst[2].get("recurrenceId")) if len(inst) > 2 else ("x", "x")
    r = api(AN, "POST", "/api/pim/calendar/event/delete", {"id": series, "instance": rid1})
    check("one skipped", r[0] == 200 and len(st()) == 5, (r, [x["start"] for x in st()]))
    r = api(AN, "POST", "/api/pim/calendar/event", {"id": series, "instance": rid2, "calendar": cal, "title": "Standup (long)", "start": rid2, "duration": "PT45M", "time_zone": "Europe/Berlin", "alert_min": 5})
    t = [x["title"] for x in st()]
    check("one changed: only it", r[0] == 200 and t.count("Standup (long)") == 1 and t.count("Standup") == 4, (r, t))
    g = api(AN, "GET", f"/api/pim/calendar/event?id={series}")
    check("the series as kept: its rule", g[0] == 200 and g[1]["event"]["recurrenceRule"]["frequency"] == "weekly" and g[1]["event"]["recurrenceRule"].get("count") == 6, g)
    r = api(AN, "POST", "/api/pim/calendar/event", {"id": series, "calendar": cal, "title": "Daily standup", "start": f"{mon}T09:00:00", "duration": "PT15M", "time_zone": "Europe/Berlin",
                                                     "repeat": {"freq": "weekly", "by_day": ["mo", "we"], "count": 6}, "alert_min": 5})
    t = [x["title"] for x in st()]
    check("the series renamed; the changed one keeps its title, the skipped one stays away", r[0] == 200 and t.count("Daily standup") == 4 and t.count("Standup (long)") == 1, (r, t))

    # ---- every other day, made and changed on the page (Round 45) ----
    AN.load("/calendar")
    AN.wait("!!document.querySelector('#cal-new')", 10)
    AN.js("document.querySelector('#cal-new').click()")
    AN.wait("!!document.querySelector('#cal-ev-title')", 5)
    AN.focus('#cal-ev-title'); AN.type('Every other day')
    AN.js(f"""(() => {{ const s = (id, v) => {{ const x = document.getElementById(id); x.value = v; x.dispatchEvent(new Event('change')); }};
      s('cal-ev-date', '{mon}'); s('cal-ev-time', '07:00'); s('cal-ev-end-time', '07:30'); s('cal-ev-repeat', 'daily'); }})()""")
    check("the repeat's row: every n days, nothing stray in it", AN.wait("!!document.querySelector('#cal-ev-every')", 5) and 'null' not in AN.text('.cal-rep'), AN.text('.cal-rep'))
    AN.js("""(() => { const e = document.getElementById('cal-ev-every'); e.value = '2'; e.dispatchEvent(new Event('input')); e.dispatchEvent(new Event('change'));
      const s = document.getElementById('cal-ev-ends'); s.value = 'count'; s.dispatchEvent(new Event('change'));
      const c = document.getElementById('cal-ev-count'); c.value = '5'; c.dispatchEvent(new Event('change')); })()""")
    AN.js("document.querySelector('#cal-ev-save').click()")
    check("every other day: saved", AN.wait("!document.querySelector('#cal-ev-title')", 15), AN.text('#status'))
    eod = lambda: sorted(x["start"][:10] for x in events(AN, mon, mon + timedelta(days=14)).get("events", []) if x.get("title") == "Every other day")
    want = [str(mon + timedelta(days=2 * i)) for i in range(5)]
    check("... every other day, 5 times", until(lambda: eod() == want, 10), eod())
    AN.js("document.querySelector('[data-view=\"agenda\"]').click()")
    AN.wait("[...document.querySelectorAll('.cal-ag-row')].filter(r => r.textContent.includes('Every other day')).length > 1", 15)
    AN.js("[...document.querySelectorAll('.cal-ag-row')].filter(r => r.textContent.includes('Every other day'))[1].click()")
    check("an occurrence says how it repeats: every 2 days", AN.wait("(document.querySelector('#cal-pop-repeat') || {}).textContent.includes('every 2 days')", 10), AN.text('.cal-pop'))
    AN.js("document.querySelector('#cal-ev-edit').click()")
    AN.wait("!!document.querySelector('#cal-which-all')", 5)
    AN.js("document.querySelector('#cal-which-all').click()")
    check("all of them: the dialog says every 2 days", AN.wait("(document.querySelector('#cal-ev-every') || {}).value === '2' && document.querySelector('#cal-ev-repeat').value === 'daily'", 10),
          AN.js("[(document.querySelector('#cal-ev-every') || {}).value, (document.querySelector('#cal-ev-repeat') || {}).value]"))
    AN.js("document.querySelector('#cal-ev-save').click()")
    AN.wait("!document.querySelector('#cal-ev-title')", 15)
    check("saved again from the page: still every other day", until(lambda: eod() == want, 10), eod())

    # ---- calendars ----
    r = api(AN, "POST", "/api/pim/calendars", {"op": "create", "name": "Team", "color": "#2bb3a8"})
    tid = (r[1] or {}).get("id")
    check("a new calendar", r[0] == 200 and tid, r)
    r = api(AN, "POST", "/api/pim/calendars", {"op": "share", "id": tid, "share": [EM["bob"]]})
    check("shared with bob", r[0] == 200, r)
    r = api(AN, "POST", "/api/pim/calendars", {"op": "share", "id": tid, "share": [EM["bob"], "zed@example.com"]})
    check("sharing with someone not on this mail server: refused, said why", r[0] == 400 and "zed@example.com" in json.dumps(r[1]), r)
    w = api(AN, "POST", "/api/pim/calendars", {"op": "who", "id": tid})
    check("... whom with: bob", w[0] == 200 and [x["email"] for x in w[1]["with"]] == [EM["bob"]], w)
    r = api(AN, "POST", "/api/pim/calendar/event", {"calendar": tid, "title": "Team lunch", "start": f"{day}T12:00:00", "duration": "PT1H", "time_zone": "Europe/Berlin"})
    check("an event in it", r[0] == 200, r)
    sh = until(lambda: [a for a in events(BO, day, nxt).get("shared", []) if any(c.get("name") == "Team" for c in a.get("calendars", []))], 15)
    check("bob sees anna's Team, with its event", sh and any(x.get("title") == "Team lunch" for x in sh[0].get("events", [])), events(BO, day, nxt).get("shared"))
    BO.load("/calendar")
    check("... in his calendars, shared with him", BO.wait("document.querySelector('#cal-cals').textContent.includes('shared with you') && document.querySelector('#cal-cals').textContent.includes('Team')", 15), BO.text('#cal-cals'))
    # a long name; Team in a window of its own (Round 45)
    long = "Project planning for the whole of next year and the year after that"
    r = api(AN, "POST", "/api/pim/calendars", {"op": "create", "name": long, "color": "#7f7fd5"})
    r = api(AN, "POST", "/api/pim/calendars", {"op": "share", "id": (r[1] or {}).get("id"), "share": [EM["bob"]]})
    check("a calendar with a long name, shared with bob", r[0] == 200, r)
    clickable = """[...document.querySelectorAll('#cal-cals .cal-cal-menu')].every(m => { m.scrollIntoView({ block: 'center' }); const r = m.getBoundingClientRect();
      return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === m; })"""
    BO.load("/calendar")
    BO.wait("document.querySelector('#cal-cals').textContent.includes('Project planning')", 15)
    check("bob: every calendar's … can be clicked, long names too", BO.js(clickable), BO.js("[...document.querySelectorAll('#cal-cals .cal-cal')].map(r => r.textContent).join(' | ')"))
    AN.load("/calendar")
    AN.wait("document.querySelector('#cal-cals').textContent.includes('Project planning')", 15)
    check("anna: the same with her own", AN.js(clickable))
    BO.js("document.querySelector('[data-view=\"agenda\"]').click()")
    key = BO.js("([...document.querySelectorAll('#cal-cals .cal-cal')].find(r => r.textContent.includes('Team')) || {dataset: {}}).dataset.cal")
    BO.js(f"document.querySelector('#cal-cals [data-menu=\"{key}\"]').click()")
    check("the shared calendar's settings, beside it", BO.wait("!!document.querySelector('#cal-shared-where')", 5))
    BO.js("(() => { const s = document.querySelector('#cal-shared-where'); s.value = 'apart'; s.dispatchEvent(new Event('change')); document.querySelector('#cal-shared-save').click(); })()")
    check("Team in a window of its own beside bob's", BO.wait("document.querySelectorAll('.cal-pane-one').length === 2", 10), BO.text('#cal-main')[:300])
    pane = f".cal-pane-one[data-pane=\"{key}\"]"
    check("... Team lunch there, not in bob's own", BO.wait(f"(document.querySelector('{pane}') || {{}}).textContent.includes('Team lunch') && !document.querySelector('.cal-pane-one[data-pane=\"mine\"]').textContent.includes('Team lunch')", 10),
          BO.text('#cal-main')[:400])
    check("... its title: whose, read only", 'shared by' in BO.text(f'{pane} .titlebar') and 'read only' in BO.text(f'{pane} .titlebar'), BO.text(f'{pane} .titlebar'))
    check("... marked so in the list", '⧉' in BO.text('#cal-cals'))
    v = api(BO, "GET", "/api/pim/calview")
    check("kept with bob's settings", key in ((v[1] or {}).get("view") or {}).get("apart", []), v)
    BO.load("/calendar")
    check("... still apart on the page again", BO.wait("document.querySelectorAll('.cal-pane-one').length === 2", 15))
    BO.js("document.querySelector('[data-view=\"week\"]').click()")
    check("... the week too: two time grids", BO.wait("document.querySelectorAll('.cal-pane-one .cal-tg').length === 2", 10))
    BO.js(f"document.querySelector('#cal-cals [data-menu=\"{key}\"]').click()")
    BO.wait("!!document.querySelector('#cal-shared-where')", 5)
    BO.js("(() => { const s = document.querySelector('#cal-shared-where'); s.value = 'here'; s.dispatchEvent(new Event('change')); document.querySelector('#cal-shared-save').click(); })()")
    check("back among bob's own: one pane", BO.wait("!document.querySelector('.cal-pane-one') && !!document.querySelector('.cal-tg')", 10))
    r = api(BO, "POST", "/api/pim/calview", {"apart": "x"})
    check("settings that are none: refused", r[0] == 400, r)
    r = api(AN, "POST", "/api/pim/calendars", {"op": "update", "id": tid, "visible": False, "color": "#d9534f"})
    c = [x for x in events(AN, day, nxt).get("calendars", []) if x["id"] == tid]
    check("hidden, another colour", r[0] == 200 and c and c[0].get("isVisible") is False and c[0].get("color") == "#d9534f", c)

    # ---- the views ----
    AN.load("/calendar")
    AN.wait("!!document.querySelector('[data-view=\"agenda\"]')", 10)
    AN.js("document.querySelector('[data-view=\"agenda\"]').click()")
    check("agenda: Planning in it", AN.wait("[...document.querySelectorAll('.cal-ag-row')].some(r => r.textContent.includes('Planning'))", 15), AN.text('#cal-main')[:400])
    check("... Team lunch not (its calendar hidden)", not AN.js("[...document.querySelectorAll('.cal-ag-row')].some(r => r.textContent.includes('Team lunch'))"))
    AN.js("[...document.querySelectorAll('.cal-ag-row')].find(r => r.textContent.includes('Planning')).click()")
    check("the event: who comes, their answers", AN.wait("document.querySelectorAll('.cal-pop .cal-pp').length === 3", 5) and 'declined' in AN.text('.cal-pop') and 'accepted' in AN.text('.cal-pop'), AN.text('.cal-pop'))
    check("... shown as tentative, the reminder, the place", all(x in AN.text('.cal-pop') for x in ('tentative', '15 minutes before', 'room 4')), AN.text('.cal-pop'))
    AN.js("document.querySelector('#cal-ev-edit').click()")
    check("edit: the dialog with its people", AN.wait("document.querySelectorAll('#cal-chosen .cal-person').length === 2", 5), AN.text('#cal-chosen'))
    check("... their answers shown", '✓' in AN.text('#cal-chosen') and '✗' in AN.text('#cal-chosen'), AN.text('#cal-chosen'))
    AN.js("[...document.querySelectorAll('.modal button')].find(b => b.textContent === 'cancel').click()")
    AN.js("document.querySelector('[data-view=\"month\"]').click()")
    check("month: 42 days, the events as chips", AN.wait("document.querySelectorAll('.cal-cell').length === 42 && document.querySelectorAll('.cal-chip').length > 0", 15))
    check("... the not-available one marked so", AN.js("[...document.querySelectorAll('.cal-chip.show-unavailable')].some(c => c.textContent.includes('Off sick'))") or day.month != today.month, AN.text('#cal-main')[:300])
    AN.js("document.querySelector('[data-view=\"day\"]').click()")
    check("day: one column", AN.wait("document.querySelectorAll('.cal-col').length === 1", 10))
    AN.js("""(() => { const c = document.querySelector('.cal-col'), r = c.getBoundingClientRect();
      c.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: r.left + 20, clientY: r.top + 14.25 * 40 })); })()""")
    check("a click at 14:15 opens a new event at 14:00", AN.wait("(document.querySelector('#cal-ev-time') || {}).value === '14:00'", 5), AN.js("(document.querySelector('#cal-ev-time') || {}).value"))
    AN.js("[...document.querySelectorAll('.modal button')].find(b => b.textContent === 'cancel').click()")
    AN.js("document.querySelector('[data-view=\"week\"]').click()")

    # ---- deleting ----
    pid = (titled(AN, "Planning") or [{}])[0].get("id", "x")
    r = api(AN, "POST", "/api/pim/calendar/event/delete", {"id": pid})
    check("Planning deleted", r[0] == 200 and not titled(AN, "Planning"), r)
    gone = until(lambda: not titled(BO, "Planning") or titled(BO, "Planning")[0].get("status") == "cancelled", 20)
    check("... bob's copy cancelled or gone", gone, titled(BO, "Planning"))
    r = api(AN, "POST", "/api/pim/calendar/event/delete", {"id": series})
    check("the standups deleted, all of them", r[0] == 200 and not st(), [x["title"] for x in st()])

    for n, b in (("anna", AN), ("bob", BO)):
        check(f"no page errors ({n})", not [x for x in b.errors if not any(c in x for c in ('status of 400', 'status of 401', 'status of 404'))], b.errors)
finally:
    for b in browsers:
        b.close()
sys.exit(check.done())
