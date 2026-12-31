//! The calendar (Round 44): what maildot's calendar does and more, over each person's calendars
//! at their mail server (JMAP for calendars, Stalwart 0.16 and 1.x), as them (`Node::mail_as`).
//!
//! - Events with all they carry: repeats (`recurrenceRule`), a reminder, where, notes, private,
//!   and how the time shows to others: busy, tentative, free or not available (Stalwart keeps
//!   `freeBusyStatus` and `status`; "not available" is busy with the keyword "not available").
//!   Changed as a series or one occurrence (`recurrenceOverrides`, set whole), deleted, or one
//!   occurrence skipped.
//! - People included: osada's people of every OU (whichever mail instance their mailbox is on)
//!   and outside addresses; the mail server sends the invitations (`sendSchedulingMessages`),
//!   their answers come back to the organiser's copy. Answering an invitation.
//! - Availability: someone's busy times over a span, read as them at their own mail server
//!   (`Principal/getAvailability` for themselves): times and how they show, never titles.
//! - Status and working hours: osada's own (the hooks keep them with the person's settings):
//!   available, busy, away, not available, or automatic (by the hours and the calendar), a note,
//!   until when; the hours each weekday in a time zone. The page works out what shows now.
//! - Calendars: a new one, its name and colour, shown or not, shared to read with people on the
//!   same mail server.

use super::*;

/// What the page asks of the person's events: these properties.
const EVENT_PROPS: [&str; 22] = [
    "title", "start", "duration", "timeZone", "showWithoutTime", "calendarIds", "locations", "description", "recurrenceId", "baseEventId",
    "freeBusyStatus", "status", "keywords", "alerts", "participants", "privacy", "recurrenceRule", "recurrenceOverrides", "uid",
    "organizerCalendarAddress", "color", "updated",
];
/// The keyword that makes a busy time "not available".
const NOT_AVAILABLE: &str = "not available";

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/pim/calendar", get(calendar))
        .route("/api/pim/calendar/event", get(get_event).post(save_event))
        .route("/api/pim/calendar/event/delete", post(delete_event))
        .route("/api/pim/calendar/event/reply", post(reply))
        .route("/api/pim/calendars", post(calendars))
        .route("/api/pim/people", get(people))
        .route("/api/pim/availability", post(availability))
        .route("/api/pim/presence", get(presence_get).post(presence_set))
        .route("/api/pim/calview", get(calview_get).post(calview_set))
}

fn my_addresses(u: &User) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(m) = &u.mailbox {
        out.push(m.address.to_ascii_lowercase());
        for a in m.aliases.iter().flatten() {
            out.push(a.to_ascii_lowercase());
        }
    }
    out
}

/// The JMAP calls as `u`, their responses by tag (a method's error as an Err).
async fn jmap(app: &App, u: &User, calls: Value) -> Result<BTreeMap<String, Value>, Response> {
    if u.mailbox.is_none() {
        return Err(fail(StatusCode::NOT_FOUND, "you have no mailbox, so no calendar"));
    }
    jmap_why(app, u, calls).await.map_err(|e| fail(StatusCode::BAD_GATEWAY, e))
}

/// As `jmap`, why not in words.
async fn jmap_why(app: &App, u: &User, calls: Value) -> Result<BTreeMap<String, Value>, String> {
    let iss = app.opts.hooks.as_ref().and_then(|h| h.issuer()).ok_or("osada has no public address (OSADA_PUBLIC_URL) to sign for the mail server")?;
    let v = app.node.mail_as(u, &iss, calls).await?;
    if let Some(err) = v.as_array().and_then(|l| l.iter().find(|x| x[0] == "error")) {
        return Err(format!("the mail server: {}", err[1]));
    }
    Ok(responses(&v))
}

/// A /set's outcome: the created / updated one, or why not.
fn set_result(r: &BTreeMap<String, Value>, tag: &str, key: &str) -> Result<Value, Response> {
    let s = r.get(tag).ok_or_else(|| fail(StatusCode::BAD_GATEWAY, "the mail server did not answer"))?;
    for (what, field) in [("created", "notCreated"), ("updated", "notUpdated"), ("destroyed", "notDestroyed")] {
        if let Some(e) = s[field].get(key) {
            let why = e["description"].as_str().unwrap_or("refused");
            let props = e["properties"].as_array().map(|p| p.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            return Err(fail(StatusCode::BAD_REQUEST, format!("the mail server: {why}{}", if props.is_empty() { String::new() } else { format!(" ({props})") })));
        }
        if what == "destroyed" {
            if s[what].as_array().is_some_and(|l| l.iter().any(|x| x == key)) {
                return Ok(json!({ "ok": true }));
            }
        } else if let Some(v) = s[what].get(key) {
            return Ok(if v.is_null() { json!({ "ok": true }) } else { v.clone() });
        }
    }
    Ok(json!({ "ok": true }))
}

// ---- events ----

/// The person's calendars and their events between `from` and `to` (UTC, RFC 3339), repeats
/// expanded; who they are at the mail server (their addresses), to find them among an event's
/// participants; and the calendars others share with them (read only), by account.
async fn calendar(State(app): State<Arc<App>>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<Range>) -> Response {
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    crate::activity::record(3, "mail", "calendar_read", &u.name, "calendar", Value::Null, None);
    if u.mailbox.is_none() {
        return fail(StatusCode::NOT_FOUND, "you have no mailbox, so no calendar");
    }
    let events = |acct: Option<&str>, t: &str| {
        let mut c = vec![
            json!(["Calendar/get", {}, format!("cals{t}")]),
            json!(["CalendarEvent/query", { "filter": { "after": q.from, "before": q.to }, "expandRecurrences": true, "sort": [{ "property": "start", "isAscending": true }], "limit": 3000 }, format!("q{t}")]),
            json!(["CalendarEvent/get", { "#ids": { "resultOf": format!("q{t}"), "name": "CalendarEvent/query", "path": "/ids" }, "properties": EVENT_PROPS }, format!("ev{t}")]),
        ];
        if let Some(a) = acct {
            for x in &mut c {
                x[1]["accountId"] = json!(a);
            }
        }
        c
    };
    let mut calls = vec![json!(["x:session", {}, "session"])];
    calls.extend(events(None, ""));
    // (a mail node of osada before 0.3.20 does not know x:session: the person's own calendars then)
    let r = match jmap(&app, &u, Value::Array(calls)).await {
        Ok(r) => r,
        Err(_) => try_resp!(jmap(&app, &u, Value::Array(events(None, ""))).await),
    };
    // the calendars others share with the person: their accounts
    let primary = r.get("session").and_then(|x| x["primary"].as_str()).map(str::to_string);
    let others: Vec<(String, String)> = r.get("session").and_then(|x| x["accounts"].as_object()).into_iter().flatten()
        .filter(|(k, v)| v["calendars"] == true && Some(k.as_str()) != primary.as_deref())
        .map(|(k, v)| (k.clone(), v["name"].as_str().unwrap_or(k).to_string()))
        .take(20)
        .collect();
    let mut shared = Vec::new();
    if !others.is_empty() {
        let calls: Vec<Value> = others.iter().enumerate().flat_map(|(i, (a, _))| events(Some(a), &format!("-{i}"))).collect();
        match jmap(&app, &u, Value::Array(calls)).await {
            Ok(s) => {
                for (i, (a, name)) in others.iter().enumerate() {
                    shared.push(json!({ "account": a, "name": name,
                        "calendars": s.get(&format!("cals-{i}")).map(|c| c["list"].clone()).unwrap_or(json!([])),
                        "events": s.get(&format!("ev-{i}")).map(|e| e["list"].clone()).unwrap_or(json!([])) }));
                }
            }
            Err(_) => shared.push(json!({ "error": "the calendars shared with you could not be read" })),
        }
    }
    ok(json!({
        "calendars": r.get("cals").map(|c| c["list"].clone()).unwrap_or(json!([])),
        "events": r.get("ev").map(|e| e["list"].clone()).unwrap_or(json!([])),
        "shared": shared,
        "me": my_addresses(&u),
    }))
}

#[derive(Deserialize)]
struct IdQuery {
    id: String,
}

/// One event as it is kept (a series: its first occurrence and its rule).
async fn get_event(State(app): State<Arc<App>>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<IdQuery>) -> Response {
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    let r = try_resp!(jmap(&app, &u, json!([["CalendarEvent/get", { "ids": [q.id], "properties": EVENT_PROPS }, "g"]])).await);
    match r.get("g").and_then(|g| g["list"].get(0)).cloned() {
        Some(e) => ok(json!({ "event": e, "me": my_addresses(&u) })),
        None => fail(StatusCode::NOT_FOUND, "no such event (deleted meanwhile?)"),
    }
}

#[derive(Deserialize, Default)]
struct Repeat {
    /// daily, weekly, monthly, yearly
    freq: String,
    #[serde(default)]
    interval: Option<u32>,
    /// mo … su (weekly)
    #[serde(default)]
    by_day: Vec<String>,
    #[serde(default)]
    count: Option<u32>,
    /// a local date-time, `2027-03-01T00:00:00`
    #[serde(default)]
    until: Option<String>,
}

#[derive(Deserialize)]
struct Person {
    email: String,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct EventReq {
    /// the event to change (its series: baseEventId when an occurrence was picked); none: a new one
    #[serde(default)]
    id: Option<String>,
    /// change only this occurrence (its recurrenceId) of the series `id`
    #[serde(default)]
    instance: Option<String>,
    calendar: String,
    title: String,
    /// local date-time, `2026-11-18T10:00:00`
    start: String,
    /// ISO 8601, `PT1H`, `P1D`
    duration: String,
    #[serde(default)]
    time_zone: Option<String>,
    #[serde(default)]
    all_day: bool,
    #[serde(default)]
    location: String,
    #[serde(default)]
    description: String,
    /// busy, tentative, free, unavailable
    #[serde(default)]
    show: Option<String>,
    /// minutes before; none: no reminder
    #[serde(default)]
    alert_min: Option<i64>,
    #[serde(default)]
    repeat: Option<Repeat>,
    #[serde(default)]
    private: bool,
    /// people included (besides the person themselves)
    #[serde(default)]
    people: Vec<Person>,
}

fn valid_local(s: &str) -> bool {
    let b = s.as_bytes();
    s.is_ascii() && s.len() == 19 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':' && s.chars().filter(|c| c.is_ascii_digit()).count() == 14
}
/// `2026-12-08T10:00:00Z`, `2026-12-08T10:00:00.000+01:00`
fn valid_utc(s: &str) -> bool {
    s.is_ascii() && s.len() >= 20 && s.len() <= 35 && valid_local(&s[..19]) && {
        let rest = s[19..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
        rest == "Z" || (rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) && rest.as_bytes()[3] == b':')
    }
}
fn valid_duration(s: &str) -> bool {
    s.len() <= 20 && s.starts_with('P') && s[1..].chars().all(|c| c.is_ascii_digit() || "DTHMSW".contains(c)) && s.len() > 2
}
fn valid_email(s: &str) -> bool {
    let s = s.trim();
    s.len() <= 254 && s.split_once('@').is_some_and(|(a, d)| !a.is_empty() && d.contains('.') && !s.contains(char::is_whitespace) && !s.contains(['<', '>', '"', ',', ';']))
}

/// How the time shows: freeBusyStatus, status, whether "not available".
fn show_props(show: &str) -> Result<(&'static str, &'static str, bool), Response> {
    Ok(match show {
        "" | "busy" => ("busy", "confirmed", false),
        "tentative" => ("busy", "tentative", false),
        "free" => ("free", "confirmed", false),
        "unavailable" => ("busy", "confirmed", true),
        _ => return Err(fail(StatusCode::BAD_REQUEST, "show as: busy, tentative, free or unavailable")),
    })
}

fn rule_of(r: &Repeat) -> Result<Value, Response> {
    let freq = match r.freq.as_str() {
        "daily" | "weekly" | "monthly" | "yearly" => r.freq.as_str(),
        _ => return Err(fail(StatusCode::BAD_REQUEST, "repeat: daily, weekly, monthly or yearly")),
    };
    let mut v = json!({ "@type": "RecurrenceRule", "frequency": freq });
    if let Some(i) = r.interval.filter(|i| *i > 1) {
        v["interval"] = json!(i.min(999));
    }
    let days: Vec<Value> = r.by_day.iter().filter(|d| ["mo", "tu", "we", "th", "fr", "sa", "su"].contains(&d.as_str())).map(|d| json!({ "@type": "NDay", "day": d })).collect();
    if freq == "weekly" && !days.is_empty() {
        v["byDay"] = json!(days);
    }
    if let Some(c) = r.count.filter(|c| *c > 0) {
        v["count"] = json!(c.min(5000));
    } else if let Some(u) = r.until.as_deref().filter(|u| !u.is_empty()) {
        if !valid_local(u) {
            return Err(fail(StatusCode::BAD_REQUEST, "repeat until: a date"));
        }
        v["until"] = json!(u);
    }
    Ok(v)
}

/// The participants: the person (owner, accepted) and those included (needs-action), keeping the
/// answers of those already in the event.
fn participants_of(u: &User, me: &str, people: &[Person], before: Option<&Value>) -> Result<Value, Response> {
    let mut known: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(Value::Object(m)) = before {
        for p in m.values() {
            if let Some(a) = p["calendarAddress"].as_str() {
                known.insert(a.trim_start_matches("mailto:").to_ascii_lowercase(), p.clone());
            }
        }
    }
    let mut out = serde_json::Map::new();
    let mine = known.get(me).cloned().unwrap_or_else(|| json!({}));
    out.insert("p0".into(), json!({
        "@type": "Participant", "name": if u.display.trim().is_empty() { u.name.clone() } else { u.display.clone() },
        "calendarAddress": format!("mailto:{me}"), "sendTo": { "imip": format!("mailto:{me}") },
        "roles": { "owner": true, "attendee": true },
        "participationStatus": mine["participationStatus"].as_str().unwrap_or("accepted"),
    }));
    let mut seen = vec![me.to_string()];
    for (i, p) in people.iter().enumerate() {
        let e = p.email.trim().to_ascii_lowercase();
        if !valid_email(&e) {
            return Err(fail(StatusCode::BAD_REQUEST, format!("not an address: {}", p.email)));
        }
        if seen.contains(&e) {
            continue;
        }
        seen.push(e.clone());
        let was = known.get(&e);
        out.insert(format!("p{}", i + 1), json!({
            "@type": "Participant", "name": p.name.trim(), "calendarAddress": format!("mailto:{e}"), "sendTo": { "imip": format!("mailto:{e}") },
            "roles": { "attendee": true }, "expectReply": true,
            "participationStatus": was.and_then(|w| w["participationStatus"].as_str()).unwrap_or("needs-action"),
        }));
    }
    if out.len() > 200 {
        return Err(fail(StatusCode::BAD_REQUEST, "at most 200 people in one event"));
    }
    Ok(Value::Object(out))
}

/// A new event, or a change to one (its series, or one occurrence of it).
async fn save_event(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<EventReq>) -> Response {
    try_resp!(csrf(&headers));
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    let title = b.title.trim();
    if title.is_empty() || title.len() > 500 {
        return fail(StatusCode::BAD_REQUEST, "a title (at most 500 characters)");
    }
    if !valid_local(&b.start) || !valid_duration(&b.duration) || b.calendar.is_empty() || b.location.len() > 1000 || b.description.len() > 50_000 {
        return fail(StatusCode::BAD_REQUEST, "a start (2026-11-18T10:00:00), a duration (PT1H) and a calendar");
    }
    let (fb, status, na) = try_resp!(show_props(b.show.as_deref().unwrap_or("")));
    let me = my_addresses(&u).into_iter().next().unwrap_or_default();
    crate::activity::record(1, "mail", if b.id.is_some() { "calendar_event_changed" } else { "calendar_event_made" }, &u.name, title, Value::Null, None);

    // the series as it is now (a change): its keywords, participants, overrides
    let before = match &b.id {
        Some(id) => {
            let r = try_resp!(jmap(&app, &u, json!([["CalendarEvent/get", { "ids": [id], "properties": EVENT_PROPS }, "g"]])).await);
            match r.get("g").and_then(|g| g["list"].get(0)).cloned() {
                Some(e) => Some(e),
                None => return fail(StatusCode::NOT_FOUND, "no such event (deleted meanwhile?)"),
            }
        }
        None => None,
    };
    let mut keywords = before.as_ref().and_then(|e| e["keywords"].as_object().cloned()).unwrap_or_default();
    keywords.remove(NOT_AVAILABLE);
    if na {
        keywords.insert(NOT_AVAILABLE.into(), json!(true));
    }
    let mut ev = json!({
        "title": title, "start": b.start, "duration": b.duration, "showWithoutTime": b.all_day,
        "freeBusyStatus": fb, "status": status, "privacy": if b.private { "private" } else { "public" },
        "keywords": if keywords.is_empty() { Value::Null } else { Value::Object(keywords) },
        "locations": if b.location.trim().is_empty() { Value::Null } else { json!({ "l1": { "@type": "Location", "name": b.location.trim() } }) },
        "description": if b.description.trim().is_empty() { Value::Null } else { json!(b.description.trim()) },
        "alerts": match b.alert_min { Some(m) if (0..=40320).contains(&m) => json!({ "a1": { "@type": "Alert", "trigger": { "@type": "OffsetTrigger", "offset": format!("-PT{m}M") } } }), _ => Value::Null },
    });
    if !b.all_day {
        if let Some(tz) = b.time_zone.as_deref().filter(|t| !t.is_empty() && t.len() < 64) {
            ev["timeZone"] = json!(tz);
        }
    } else {
        ev["timeZone"] = Value::Null;
    }
    let invites = !b.people.is_empty() || before.as_ref().is_some_and(|e| e["participants"].as_object().is_some_and(|p| p.len() > 1));
    if invites {
        if me.is_empty() {
            return fail(StatusCode::BAD_REQUEST, "you have no mail address to invite from");
        }
        ev["participants"] = try_resp!(participants_of(&u, &me, &b.people, before.as_ref().map(|e| &e["participants"])));
        ev["organizerCalendarAddress"] = json!(format!("mailto:{me}"));
        if b.people.is_empty() {
            // everyone taken out: no participants left
            ev["participants"] = Value::Null;
            ev["organizerCalendarAddress"] = Value::Null;
        }
    }

    let (call, key) = match (&b.id, &b.instance) {
        (None, _) => {
            ev["calendarIds"] = json!({ b.calendar.clone(): true });
            ev["recurrenceRule"] = match &b.repeat { Some(r) => try_resp!(rule_of(r)), None => Value::Null };
            if let Some(o) = ev.as_object_mut() {
                o.retain(|_, v| !v.is_null());
            }
            (json!({ "create": { "n": ev } }), "n".to_string())
        }
        (Some(id), None) => {
            ev["calendarIds"] = json!({ b.calendar.clone(): true });
            ev["recurrenceRule"] = match &b.repeat { Some(r) => try_resp!(rule_of(r)), None => Value::Null };
            (json!({ "update": { id.clone(): ev } }), id.clone())
        }
        (Some(id), Some(rid)) => {
            if !valid_local(rid) {
                return fail(StatusCode::BAD_REQUEST, "which occurrence (its recurrenceId)");
            }
            // one occurrence: an override with what differs, the series' overrides kept
            let mut overrides = before.as_ref().and_then(|e| e["recurrenceOverrides"].as_object().cloned()).unwrap_or_default();
            let mut o = serde_json::Map::new();
            for k in ["title", "start", "duration", "showWithoutTime", "freeBusyStatus", "status", "description", "locations", "keywords", "alerts", "privacy"] {
                if before.as_ref().is_none_or(|e| e[k] != ev[k]) {
                    o.insert(k.into(), ev[k].clone());
                }
            }
            overrides.insert(rid.clone(), Value::Object(o));
            (json!({ "update": { id.clone(): { "recurrenceOverrides": overrides } } }), id.clone())
        }
    };
    let mut args = call;
    if invites {
        args["sendSchedulingMessages"] = json!(true);
    }
    let r = try_resp!(jmap(&app, &u, json!([["CalendarEvent/set", args, "s"]])).await);
    match set_result(&r, "s", &key) {
        Ok(v) => ok(json!({ "id": v.get("id").cloned().unwrap_or(json!(key)) })),
        Err(e) => e,
    }
}

#[derive(Deserialize)]
struct DeleteReq {
    id: String,
    /// only this occurrence (its recurrenceId): skipped
    #[serde(default)]
    instance: Option<String>,
}

async fn delete_event(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<DeleteReq>) -> Response {
    try_resp!(csrf(&headers));
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    let r = try_resp!(jmap(&app, &u, json!([["CalendarEvent/get", { "ids": [b.id], "properties": ["title", "participants", "recurrenceOverrides"] }, "g"]])).await);
    let Some(e) = r.get("g").and_then(|g| g["list"].get(0)).cloned() else {
        return fail(StatusCode::NOT_FOUND, "no such event (deleted meanwhile?)");
    };
    let invites = e["participants"].as_object().is_some_and(|p| p.len() > 1);
    crate::activity::record(1, "mail", "calendar_event_deleted", &u.name, e["title"].as_str().unwrap_or(""), json!({ "one": b.instance.is_some() }), None);
    let mut args = match &b.instance {
        None => json!({ "destroy": [b.id] }),
        Some(rid) => {
            if !valid_local(rid) {
                return fail(StatusCode::BAD_REQUEST, "which occurrence (its recurrenceId)");
            }
            let mut overrides = e["recurrenceOverrides"].as_object().cloned().unwrap_or_default();
            overrides.insert(rid.clone(), json!({ "excluded": true }));
            json!({ "update": { b.id.clone(): { "recurrenceOverrides": overrides } } })
        }
    };
    if invites {
        args["sendSchedulingMessages"] = json!(true);
    }
    let r = try_resp!(jmap(&app, &u, json!([["CalendarEvent/set", args, "s"]])).await);
    match set_result(&r, "s", &b.id) {
        Ok(_) => ok(json!({ "ok": true })),
        Err(e) => e,
    }
}

#[derive(Deserialize)]
struct ReplyReq {
    id: String,
    /// accepted, tentative, declined
    answer: String,
}

/// The person's answer to an invitation: their participationStatus, sent to the organiser.
async fn reply(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<ReplyReq>) -> Response {
    try_resp!(csrf(&headers));
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    if !["accepted", "tentative", "declined"].contains(&b.answer.as_str()) {
        return fail(StatusCode::BAD_REQUEST, "accepted, tentative or declined");
    }
    let r = try_resp!(jmap(&app, &u, json!([["CalendarEvent/get", { "ids": [b.id], "properties": ["title", "participants"] }, "g"]])).await);
    let Some(e) = r.get("g").and_then(|g| g["list"].get(0)).cloned() else {
        return fail(StatusCode::NOT_FOUND, "no such event (deleted meanwhile?)");
    };
    let mine = my_addresses(&u);
    let Some(key) = e["participants"].as_object().and_then(|m| {
        m.iter().find(|(_, p)| p["calendarAddress"].as_str().is_some_and(|a| mine.contains(&a.trim_start_matches("mailto:").to_ascii_lowercase()))).map(|(k, _)| k.clone())
    }) else {
        return fail(StatusCode::BAD_REQUEST, "you are not among its people");
    };
    crate::activity::record(1, "mail", "calendar_reply", &u.name, e["title"].as_str().unwrap_or(""), json!({ "answer": b.answer }), None);
    let r = try_resp!(jmap(&app, &u, json!([["CalendarEvent/set", { "update": { b.id.clone(): { format!("participants/{key}/participationStatus"): b.answer } }, "sendSchedulingMessages": true }, "s"]])).await);
    match set_result(&r, "s", &b.id) {
        Ok(_) => ok(json!({ "ok": true })),
        Err(e) => e,
    }
}

// ---- calendars ----

#[derive(Deserialize)]
struct CalReq {
    /// create, update, delete, share
    op: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    visible: Option<bool>,
    /// share: the addresses to read it (replaces who had it)
    #[serde(default)]
    share: Vec<String>,
}

async fn calendars(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<CalReq>) -> Response {
    try_resp!(csrf(&headers));
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    let color_ok = |c: &str| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit());
    let mut props = serde_json::Map::new();
    if let Some(n) = b.name.as_deref() {
        let n = n.trim();
        if n.is_empty() || n.len() > 200 {
            return fail(StatusCode::BAD_REQUEST, "a name (at most 200 characters)");
        }
        props.insert("name".into(), json!(n));
    }
    if let Some(c) = b.color.as_deref() {
        if !color_ok(c) {
            return fail(StatusCode::BAD_REQUEST, "a colour: #rrggbb");
        }
        props.insert("color".into(), json!(c));
    }
    if let Some(v) = b.visible {
        props.insert("isVisible".into(), json!(v));
    }
    let id = b.id.clone().unwrap_or_default();
    if b.op == "who" {
        // whom a calendar is shared with, by address
        let r = try_resp!(jmap(&app, &u, json!([["Calendar/get", { "ids": [id], "properties": ["name", "shareWith"] }, "c"], ["Principal/get", { "properties": ["email", "name"] }, "p"]])).await);
        let list = r.get("p").and_then(|p| p["list"].as_array().cloned()).unwrap_or_default();
        let with: Vec<Value> = r.get("c").and_then(|c| c["list"][0]["shareWith"].as_object().cloned()).unwrap_or_default().keys()
            .map(|k| match list.iter().find(|p| p["id"] == *k) { Some(p) => json!({ "email": p["email"], "name": p["name"] }), None => json!({ "email": k, "name": "" }) })
            .collect();
        return ok(json!({ "with": with }));
    }
    let (args, key) = match b.op.as_str() {
        "create" => {
            if !props.contains_key("name") {
                return fail(StatusCode::BAD_REQUEST, "a name");
            }
            (json!({ "create": { "c": props } }), "c".to_string())
        }
        "update" if !id.is_empty() => (json!({ "update": { id.clone(): props } }), id.clone()),
        "delete" if !id.is_empty() => (json!({ "destroy": [id], "onDestroyRemoveEvents": true }), id.clone()),
        "share" if !id.is_empty() => {
            // the principals (people of this mail server) with these addresses
            let want: Vec<String> = b.share.iter().map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();
            if want.iter().any(|w| !valid_email(w)) || want.len() > 100 {
                return fail(StatusCode::BAD_REQUEST, "addresses (at most 100)");
            }
            let r = try_resp!(jmap(&app, &u, json!([["Principal/get", { "properties": ["email", "name"] }, "p"]])).await);
            let list = r.get("p").and_then(|p| p["list"].as_array().cloned()).unwrap_or_default();
            let mut share = serde_json::Map::new();
            let mut elsewhere = Vec::new();
            for w in &want {
                match list.iter().find(|p| p["email"].as_str().is_some_and(|e| e.eq_ignore_ascii_case(w))) {
                    Some(p) => {
                        share.insert(p["id"].as_str().unwrap_or_default().to_string(), json!({ "mayReadFreeBusy": true, "mayReadItems": true }));
                    }
                    None => elsewhere.push(w.clone()),
                }
            }
            if !elsewhere.is_empty() {
                return fail(StatusCode::BAD_REQUEST, format!("not on your mail server (a calendar is shared there only; include them in events instead): {}", elsewhere.join(", ")));
            }
            (json!({ "update": { id.clone(): { "shareWith": share } } }), id.clone())
        }
        _ => return fail(StatusCode::BAD_REQUEST, "create, update, delete or share (with an id)"),
    };
    crate::activity::record(1, "mail", "calendar_changed", &u.name, &b.op, json!({ "id": id }), None);
    let r = try_resp!(jmap(&app, &u, json!([["Calendar/set", args, "s"]])).await);
    match set_result(&r, "s", &key) {
        Ok(v) => ok(json!({ "id": v.get("id").cloned().unwrap_or(json!(key)) })),
        Err(e) => e,
    }
}

// ---- people, their status and availability ----

fn hooks(app: &App) -> Option<&Arc<dyn Hooks>> {
    app.opts.hooks.as_ref()
}

fn pref_json(app: &App, sub: &str, name: &str) -> Value {
    hooks(app).and_then(|h| h.pref(sub, name)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or(Value::Null)
}

/// Everyone to include: osada's people with a mailbox, of every OU (whichever mail instance), with
/// their status and working hours as they set them.
async fn people(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    let p = app.node.cluster_state().placement;
    let status: BTreeMap<String, Value> = hooks(&app).map(|h| h.prefs_named("presence")).unwrap_or_default().into_iter().filter_map(|(s, v)| Some((s, serde_json::from_str(&v).ok()?))).collect();
    let hours: BTreeMap<String, Value> = hooks(&app).map(|h| h.prefs_named("hours")).unwrap_or_default().into_iter().filter_map(|(s, v)| Some((s, serde_json::from_str(&v).ok()?))).collect();
    let list: Vec<Value> = app.node.users().into_iter().filter(|x| !x.disabled && x.mailbox.is_some()).map(|x| json!({
        "name": x.name, "display": if x.display.trim().is_empty() { x.name.clone() } else { x.display.clone() },
        "email": x.mailbox.as_ref().map(|m| m.address.clone()),
        "ou": p.ou_path(x.ou),
        "me": x.id == u.id,
        "presence": status.get(&x.id).cloned().unwrap_or(Value::Null),
        "hours": hours.get(&x.id).cloned().unwrap_or(Value::Null),
    })).collect();
    ok(json!({ "people": list, "kept": hooks(&app).is_some() }))
}

#[derive(Deserialize)]
struct AvailReq {
    /// osada's people (their addresses)
    emails: Vec<String>,
    /// UTC, RFC 3339
    from: String,
    to: String,
}

/// When these people are busy between `from` and `to`: read as each of them at their own mail
/// server, times and how they show only.
async fn availability(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<AvailReq>) -> Response {
    try_resp!(csrf(&headers));
    let (_, _, _me) = try_resp!(signed_in(&app, &headers));
    if b.emails.len() > 30 {
        return fail(StatusCode::BAD_REQUEST, "at most 30 people at once");
    }
    let users = app.node.users();
    let mut jobs = Vec::new();
    for e in &b.emails {
        let e = e.trim().to_ascii_lowercase();
        let Some(x) = users.iter().find(|x| !x.disabled && my_addresses(x).contains(&e)).cloned() else {
            jobs.push(tokio::spawn(async move { json!({ "email": e, "known": false }) }));
            continue;
        };
        let (app2, from, to) = (app.clone(), b.from.clone(), b.to.clone());
        jobs.push(tokio::spawn(async move {
            // their events over the span (Stalwart's Principal/getAvailability says neither
            // tentative nor not available): when and how each shows, nothing else
            let calls = json!([
                ["CalendarEvent/query", { "filter": { "after": from, "before": to }, "expandRecurrences": true, "limit": 1000 }, "q"],
                ["CalendarEvent/get", { "#ids": { "resultOf": "q", "name": "CalendarEvent/query", "path": "/ids" },
                    "properties": ["start", "duration", "timeZone", "showWithoutTime", "freeBusyStatus", "status", "keywords", "participants"] }, "g"],
            ]);
            let mut out = json!({ "email": e, "known": true, "name": x.name, "presence": pref_json(&app2, &x.id, "presence"), "hours": pref_json(&app2, &x.id, "hours") });
            match jmap_why(&app2, &x, calls).await {
                Ok(r) => {
                    let mine = my_addresses(&x);
                    let busy: Vec<Value> = r.get("g").and_then(|g| g["list"].as_array().cloned()).unwrap_or_default().iter().filter_map(|ev| {
                        let answer = ev["participants"].as_object().and_then(|m| m.values().find(|p| p["calendarAddress"].as_str().is_some_and(|a| mine.contains(&a.trim_start_matches("mailto:").to_ascii_lowercase()))))
                            .and_then(|p| p["participationStatus"].as_str()).unwrap_or("accepted");
                        if ev["freeBusyStatus"] == "free" || ev["status"] == "cancelled" || answer == "declined" {
                            return None;
                        }
                        let show = if ev["keywords"].get(NOT_AVAILABLE).is_some() { "unavailable" } else if ev["status"] == "tentative" || answer == "tentative" || answer == "needs-action" { "tentative" } else { "busy" };
                        Some(json!({ "start": ev["start"], "tz": ev["timeZone"], "duration": ev["duration"], "all_day": ev["showWithoutTime"], "show": show }))
                    }).collect();
                    out["busy"] = json!(busy);
                }
                Err(e) => out["error"] = json!(format!("their calendar could not be read: {e}")),
            }
            out
        }));
    }
    let mut list = Vec::new();
    for j in jobs {
        list.push(j.await.unwrap_or(Value::Null));
    }
    ok(json!({ "people": list }))
}

/// The person's own status and working hours.
async fn presence_get(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    ok(json!({ "presence": pref_json(&app, &u.id, "presence"), "hours": pref_json(&app, &u.id, "hours"), "kept": hooks(&app).is_some() }))
}

#[derive(Deserialize)]
struct PresenceReq {
    /// available, busy, away, unavailable, auto
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    note: Option<String>,
    /// until when (UTC, RFC 3339); none: until changed
    #[serde(default)]
    until: Option<String>,
    /// {tz, days: {mo: [["09:00","17:00"]], …}}
    #[serde(default)]
    hours: Option<Value>,
    /// no working hours
    #[serde(default)]
    clear_hours: bool,
}

fn hours_ok(h: &Value) -> bool {
    let Some(o) = h.as_object() else { return false };
    let tz_ok = o.get("tz").and_then(|t| t.as_str()).is_some_and(|t| !t.is_empty() && t.len() < 64 && t.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c)));
    let hm = |s: &Value| s.as_str().is_some_and(|s| s.len() == 5 && s.as_bytes()[2] == b':' && s[..2].parse::<u8>().is_ok_and(|h| h <= 24) && s[3..].parse::<u8>().is_ok_and(|m| m < 60));
    let days_ok = o.get("days").and_then(|d| d.as_object()).is_some_and(|d| {
        d.len() <= 7
            && d.iter().all(|(k, v)| {
                ["mo", "tu", "we", "th", "fr", "sa", "su"].contains(&k.as_str())
                    && v.as_array().is_some_and(|l| l.len() <= 6 && l.iter().all(|r| r.as_array().is_some_and(|r| r.len() == 2 && hm(&r[0]) && hm(&r[1]) && r[0].as_str() < r[1].as_str())))
            })
    });
    tz_ok && days_ok && o.len() <= 2
}

async fn presence_set(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<PresenceReq>) -> Response {
    try_resp!(csrf(&headers));
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    let Some(h) = hooks(&app) else {
        return fail(StatusCode::SERVICE_UNAVAILABLE, "status and working hours are kept by osada's home node");
    };
    if let Some(s) = &b.status {
        if !["available", "busy", "away", "unavailable", "auto"].contains(&s.as_str()) {
            return fail(StatusCode::BAD_REQUEST, "available, busy, away, unavailable or auto");
        }
        let note = b.note.as_deref().unwrap_or("").trim();
        if note.len() > 200 {
            return fail(StatusCode::BAD_REQUEST, "a note of at most 200 characters");
        }
        if let Some(t) = b.until.as_deref().filter(|t| !t.is_empty()) {
            if !valid_utc(t) {
                return fail(StatusCode::BAD_REQUEST, "until: a time (RFC 3339)");
            }
        }
        let v = if s == "auto" && note.is_empty() {
            None
        } else {
            Some(json!({ "status": s, "note": note, "until": b.until.clone().filter(|t| !t.is_empty()), "set": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }).to_string())
        };
        if let Err(e) = h.set_pref(&u.id, "presence", v.as_deref()) {
            return fail(StatusCode::SERVICE_UNAVAILABLE, e);
        }
        crate::activity::record(3, "mail", "status_set", &u.name, s, Value::Null, None);
    }
    if b.hours.is_some() || b.clear_hours {
        let hours = b.hours.clone().unwrap_or(Value::Null);
        if !b.clear_hours && !hours_ok(&hours) {
            return fail(StatusCode::BAD_REQUEST, "working hours: {tz, days: {mo: [[\"09:00\", \"17:00\"]], …}}");
        }
        let v = if b.clear_hours { None } else { Some(hours.to_string()) };
        if let Err(e) = h.set_pref(&u.id, "hours", v.as_deref()) {
            return fail(StatusCode::SERVICE_UNAVAILABLE, e);
        }
        crate::activity::record(3, "mail", "hours_set", &u.name, "", Value::Null, None);
    }
    ok(json!({ "presence": pref_json(&app, &u.id, "presence"), "hours": pref_json(&app, &u.id, "hours") }))
}

// ---- how the page shows calendars (Round 45) ----

/// The person's choices for the page: the calendars shared with them hidden, those in a window
/// of their own (as maildot shows them), a colour of their own for a shared one; by
/// `<account>/<calendar>`. Kept with their settings, so they follow them to every browser.
async fn calview_get(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    ok(json!({ "view": pref_json(&app, &u.id, "calview"), "kept": hooks(&app).is_some() }))
}

fn calview_ok(v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    let key_ok = |k: &str| !k.is_empty() && k.len() <= 300 && !k.chars().any(char::is_control);
    let list_ok = |x: Option<&Value>| x.is_none_or(|l| l.as_array().is_some_and(|l| l.len() <= 200 && l.iter().all(|k| k.as_str().is_some_and(key_ok))));
    let colors_ok = o.get("colors").is_none_or(|c| c.as_object().is_some_and(|m| m.len() <= 200 && m.iter().all(|(k, c)| key_ok(k) && c.as_str().is_some_and(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())))));
    o.keys().all(|k| ["hidden", "apart", "colors"].contains(&k.as_str())) && list_ok(o.get("hidden")) && list_ok(o.get("apart")) && colors_ok
}

async fn calview_set(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    try_resp!(csrf(&headers));
    let (_, _, u) = try_resp!(signed_in(&app, &headers));
    if !calview_ok(&b) {
        return fail(StatusCode::BAD_REQUEST, "{hidden: [...], apart: [...], colors: {...}}");
    }
    let Some(h) = hooks(&app) else {
        return fail(StatusCode::SERVICE_UNAVAILABLE, "settings are kept by osada's home node");
    };
    if let Err(e) = h.set_pref(&u.id, "calview", Some(&b.to_string())) {
        return fail(StatusCode::SERVICE_UNAVAILABLE, e);
    }
    ok(json!({ "view": b }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_checked() {
        assert!(valid_local("2026-12-08T10:00:00"));
        assert!(!valid_local("2026-12-08 10:00"));
        assert!(valid_utc("2026-12-08T10:00:00Z") && valid_utc("2026-12-08T10:00:00.120+01:00") && !valid_utc("2026-12-08T10:00:00"));
        assert!(valid_duration("PT1H30M") && valid_duration("P1D") && !valid_duration("P") && !valid_duration("1H"));
        assert!(valid_email("anna@one.example.org") && !valid_email("anna") && !valid_email("a b@c.d") && !valid_email("x@y"));
        assert!(hours_ok(&json!({ "tz": "Europe/Berlin", "days": { "mo": [["09:00", "17:00"]], "fr": [["08:00", "12:00"], ["13:00", "15:30"]] } })));
        assert!(!hours_ok(&json!({ "tz": "Europe/Berlin", "days": { "mo": [["17:00", "09:00"]] } })));
        assert!(!hours_ok(&json!({ "tz": "x;y", "days": {} })));
        assert!(!hours_ok(&json!({ "tz": "UTC", "days": { "xx": [] } })));
    }

    #[test]
    fn calview_checked() {
        assert!(calview_ok(&json!({ "hidden": ["b/x"], "apart": ["b/y"], "colors": { "b/y": "#2bb3a8" } })));
        assert!(calview_ok(&json!({})));
        assert!(!calview_ok(&json!({ "apart": "b/y" })));
        assert!(!calview_ok(&json!({ "colors": { "b/y": "red" } })));
        assert!(!calview_ok(&json!({ "other": [] })));
    }

    #[test]
    fn show_and_rules() {
        assert_eq!(show_props("tentative").ok().unwrap(), ("busy", "tentative", false));
        assert_eq!(show_props("unavailable").ok().unwrap(), ("busy", "confirmed", true));
        assert!(show_props("maybe").is_err());
        let r = rule_of(&Repeat { freq: "weekly".into(), interval: Some(2), by_day: vec!["mo".into(), "xx".into(), "we".into()], count: Some(6), until: None }).ok().unwrap();
        assert_eq!(r, json!({ "@type": "RecurrenceRule", "frequency": "weekly", "interval": 2, "byDay": [{ "@type": "NDay", "day": "mo" }, { "@type": "NDay", "day": "we" }], "count": 6 }));
        assert!(rule_of(&Repeat { freq: "hourly".into(), ..Default::default() }).is_err());
    }
}
