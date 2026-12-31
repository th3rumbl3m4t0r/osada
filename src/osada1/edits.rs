//! Editing a file in the browser (Round 27): one `open` line when an editor opens a file and one
//! `close` line when it goes (with how many times it saved, how much, how long it was open), not
//! a line for every save: the editors save by themselves every few seconds, and two people with a
//! shared file open would fill the log otherwise.
//!
//! The editor asks `POST /api/edit/open {loc, path}` for an id, sends it as `x-edit-id` (an edge
//! passes it on, unlike x-shelf-* and x-osada-*) with its
//! saves and reloads, says it is still there every minute (`/api/edit/alive`) and closes with
//! `/api/edit/close` (also as the page goes away, fetch keepalive). One that went without closing
//! is closed after three minutes without a word. Saves with an id this node does not know (it
//! started since, or another node answered) are written as before.
//!
//! Live (Round 31): an editing gives the browser's event stream (`conn`, live.rs) to `open` or
//! `alive`, and where it is in the file (`place`, as the editor puts it: a cell, a paragraph, a
//! slide). Everyone with the file open then hears at once who is in it and where (`who`), that it
//! was written (`saved`, from files.rs), and that a new ready-made view of it exists (`rendition`,
//! renditions.rs). The others see a tab by a short tag of its own, never its id.
//!
//! Live cells (Round 35): an editing of a spreadsheet that may change the file says the cells it
//! changed (`POST /api/edit/cells {id, cells}`) the moment it changes them; everyone else with the
//! file open hears them at once (`cells`, numbered: every office applies them in the same order,
//! and of two changes of one cell the later wins, the other a clash shown red). osada keeps
//! nothing of them: the file is still the editors' to save.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::Duration,
};

use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::osada1::{
    auth::User,
    crypto,
    error::{AppError, Res},
    files::{self},
    App,
};

/// An editor said nothing for this long: gone.
const IDLE_MS: u64 = 180_000;
/// Its browser's live stream ended and it did not come back on a new one for this long: its tab
/// went (closed without a word, crashed, the browser gone).
const ORPHAN_MS: u64 = 15_000;
/// Open at once per person, at most.
const PER_USER: usize = 50;

struct Edit {
    user_id: i64,
    user: String,
    owner: i64,
    mount: Option<i64>,
    /// The file's storage (files::store_of): a home, a mount, a group's folder (Round 32: a group's
    /// file was its member's own before, so two members did not see each other in it).
    store: String,
    path: String,
    started: u64,
    last: u64,
    saves: u64,
    bytes: u64,
    sid: Option<String>,
    client: Option<String>,
    /// Only looking (the office opened read only), not editing (Round 29).
    view: bool,
    /// The browser's live stream (live.rs), once it said.
    conn: Option<String>,
    /// What the others see of this tab.
    tag: String,
    /// Where in the file it is, as its editor put it.
    place: Option<Value>,
    /// Since when its stream is gone (and it did not say a new one).
    orphan: Option<u64>,
    /// It may change the file (Round 35: only then are its cells passed on).
    write: bool,
}

/// A place bigger than this (as JSON) is not kept.
const PLACE_MAX: usize = 400;

impl Edit {
    fn of(&self, store: &str, path: &str) -> bool {
        self.store == store && self.path == path
    }
}

static EDITS: LazyLock<Mutex<HashMap<String, Edit>>> = LazyLock::new(Mutex::default);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/edit/open", post(open))
        .route("/api/edit/alive", post(alive))
        .route("/api/edit/close", post(close))
        .route("/api/edit/cells", post(cells))
}

/// Cells said at once bigger than this (as JSON) are refused: the save carries them.
const CELLS_MAX: usize = 256 << 10;
/// The live cells' numbers, in the order osada heard them.
static CELL_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Deserialize)]
struct CellsReq {
    id: String,
    cells: Value,
}

/// Cells an editing changed (Round 35): to everyone else with the file open, at once, numbered.
async fn cells(user: User, Json(req): Json<CellsReq>) -> Res<Json<Value>> {
    if !req.cells.is_array() || req.cells.to_string().len() > CELLS_MAX {
        return Err(AppError::bad("not cells, or too many at once"));
    }
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = m.get_mut(&req.id).filter(|e| e.user_id == user.id) else { return Err(AppError::not_found()) };
    if e.view || !e.write {
        return Err(AppError::forbidden());
    }
    e.last = now_ms();
    let (store, path, tag) = (e.store.clone(), e.path.clone(), e.tag.clone());
    let seq = CELL_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let mut told = 0;
    for (k, o) in m.iter().filter(|(k, o)| o.of(&store, &path) && k.as_str() != req.id) {
        if let Some(c) = &o.conn {
            crate::osada1::live::send(c, o.user_id, "cells", &json!({ "edit": k, "seq": seq, "user": user.username, "tag": tag, "cells": req.cells }));
            told += 1;
        }
    }
    Ok(Json(json!({ "seq": seq, "told": told })))
}

fn line(op: &str, e: &Edit, why: Option<&str>) {
    let p = format!("/{}", e.path.trim_start_matches('/'));
    let secs = now_ms().saturating_sub(e.started) / 1000;
    let mut ev = json!({
        "op": op, "user": e.user, "path": p, "how": if e.view { "viewer" } else { "editor" }, "owner": e.owner, "mount": e.mount,
        "sid": e.sid, "client": e.client,
    });
    // Round 47: the item's classification; a classified one's opening written whatever the level
    let class = crate::osada1::classes::level(&e.store, &e.path);
    if class > 0 {
        ev["class"] = json!(crate::osada1::classes::name(class));
    }
    if op == "close" {
        ev["saves"] = json!(e.saves);
        ev["bytes"] = json!(e.bytes);
        ev["secs"] = json!(secs);
        if let Some(w) = why {
            ev["why"] = json!(w);
        }
    }
    crate::logstore::record_classified("files", 1, ev, class);
}

#[derive(Deserialize)]
struct OpenReq {
    loc: String,
    path: String,
    #[serde(default)]
    view: bool,
    /// The browser's live stream.
    #[serde(default)]
    conn: Option<String>,
}

async fn open(State(app): State<Arc<App>>, user: User, Json(req): Json<OpenReq>) -> Res<Json<Value>> {
    let t = files::resolve(&app, &user, &req.loc, &req.path).await?;
    if t.path.is_root() {
        return Err(AppError::bad("no file"));
    }
    let r = crate::activity::current();
    let id = crypto::random_token(16);
    let now = now_ms();
    let conn = req.conn.filter(|c| crate::osada1::live::known(c, user.id));
    let e = Edit {
        user_id: user.id, user: user.username.clone(), owner: t.owner, mount: t.mount, store: files::store_of(&t), path: t.path.to_string(), started: now, last: now, saves: 0, bytes: 0,
        sid: r.sid, client: r.client, view: req.view, conn, tag: crypto::random_token(4), place: None, orphan: None, write: t.write,
    };
    line("open", &e, None);
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    let mut pushed_out = None;
    if m.values().filter(|x| x.user_id == user.id).count() >= PER_USER {
        // the oldest of theirs goes
        if let Some(k) = m.iter().filter(|(_, x)| x.user_id == user.id).min_by_key(|(_, x)| x.last).map(|(k, _)| k.clone()) {
            if let Some(old) = m.remove(&k) {
                line("close", &old, Some("too many open"));
                tell_who(&m, &old.store, &old.path);
                pushed_out = Some(k);
            }
        }
    }
    let (store, path) = (e.store.clone(), e.path.clone());
    m.insert(id.clone(), e);
    tell_who(&m, &store, &path);
    let who = who_of(&m, &id);
    drop(m);
    if let Some(k) = pushed_out {
        crate::osada1::rooms::left(&k);
    }
    // open in a program (Round 40): the editor stays read only while it is
    let lock = crate::osada1::locks::blocking(&store, &path, false).first().map(|l| l.json(user.id));
    Ok(Json(json!({ "id": id, "who": who, "lock": lock })))
}

/// Who has the file of edit `id` open (Round 29), the editor itself too: each person once, with
/// since when, whether only looking, how many windows, and which is the asker. Round 31: each
/// person's tabs too (`tabs`: tag, looking or editing, where, and `here` for the asker's own).
fn who_of(m: &HashMap<String, Edit>, id: &str) -> Vec<Value> {
    let Some(me) = m.get(id) else { return Vec::new() };
    let mut mine: Vec<(&String, &Edit)> = m.iter().filter(|(_, e)| e.of(&me.store, &me.path)).collect();
    mine.sort_by_key(|(_, e)| e.started);
    let mut by: Vec<(i64, String, u64, bool, u32, Vec<Value>)> = Vec::new();
    for (k, e) in mine {
        let tab = json!({ "tag": e.tag, "view": e.view, "place": e.place, "here": k == id });
        match by.iter_mut().find(|x| x.0 == e.user_id) {
            Some(x) => {
                x.2 = x.2.min(e.started);
                x.3 &= e.view;
                x.4 += 1;
                x.5.push(tab);
            }
            None => by.push((e.user_id, e.user.clone(), e.started, e.view, 1, vec![tab])),
        }
    }
    by.sort_by_key(|x| x.2);
    by.into_iter()
        .map(|(uid, user, since, view, windows, tabs)| json!({ "user": user, "since": since, "view": view, "windows": windows, "me": uid == me.user_id, "tabs": tabs }))
        .collect()
}

/// Everyone with the file open hears who is in it now (`who`, live.rs).
fn tell_who(m: &HashMap<String, Edit>, store: &str, path: &str) {
    for (k, e) in m.iter().filter(|(_, e)| e.of(store, path)) {
        if let Some(c) = &e.conn {
            crate::osada1::live::send(c, e.user_id, "who", &json!({ "edit": k, "who": who_of(m, k) }));
        }
    }
}

/// The file was written (files.rs): everyone else with it open hears at once (`saved`). `by_edit`:
/// the editing that saved, which knows.
pub fn changed(store: &str, path: &str, etag: &str, by: &User, by_edit: Option<&str>) {
    // the room of the Craft editors that have it open, when it was not the room itself (Round 62)
    crate::osada1::rooms::written(store, path, etag, None);
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    for (k, e) in m.iter().filter(|(k, e)| e.of(store, path) && Some(k.as_str()) != by_edit) {
        if let Some(c) = &e.conn {
            crate::osada1::live::send(c, e.user_id, "saved", &json!({ "edit": k, "etag": etag, "user": by.username, "mine": e.user_id == by.id }));
        }
    }
}

/// A new ready-made view of the file (renditions.rs): everyone with it open hears.
pub fn rendered(store: &str, path: &str, etag: &str) {
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    for (k, e) in m.iter().filter(|(_, e)| e.of(store, path)) {
        if let Some(c) = &e.conn {
            crate::osada1::live::send(c, e.user_id, "rendition", &json!({ "edit": k, "etag": etag }));
        }
    }
}

/// The file's comments changed (comments.rs, Round 32): everyone with it open hears (`comments`),
/// with what happened in `what`.
pub fn commented(store: &str, path: &str, what: &Value) {
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    for (k, e) in m.iter().filter(|(_, e)| e.of(store, path)) {
        if let Some(c) = &e.conn {
            let mut d = what.clone();
            d["edit"] = json!(k);
            crate::osada1::live::send(c, e.user_id, "comments", &d);
        }
    }
}

/// Whether `id` is `user_id`'s editing (not only looking) of the file (comments.rs: who may take
/// the waiting comments into it).
pub fn editing(id: &str, user_id: i64, store: &str, path: &str) -> bool {
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    m.get(id).is_some_and(|e| e.user_id == user_id && !e.view && e.of(store, path))
}

/// Whether `id` is `user_id`'s editing of the file, looking on or not (rooms.rs).
pub fn of_file(id: &str, user_id: i64, store: &str, path: &str) -> bool {
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    m.get(id).is_some_and(|e| e.user_id == user_id && e.of(store, path))
}

/// The file of the editing `id` is there now, and its editor goes along (rooms.rs).
pub fn goes(id: &str, path: &str) {
    if let Some(e) = EDITS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
        e.path = path.into();
    }
}

/// Whether the editing came to change the file, and may.
pub fn writes(id: &str) -> bool {
    EDITS.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|e| !e.view && e.write)
}

/// `event` to the page of the editing `id` (rooms.rs).
pub fn tell(id: &str, event: &str, mut data: Value) {
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((c, uid)) = m.get(id).and_then(|e| Some((e.conn.as_ref()?, e.user_id))) {
        data["edit"] = json!(id);
        crate::osada1::live::send(c, uid, event, &data);
    }
}

/// Who has the file open in osada's pages now (Round 40: a lock is not given while somebody else
/// edits it here, and the desktop app shows who has it before it opens it in a program): each
/// person once, with since when (seconds) and whether only looking (all of their tabs only look).
pub fn open_now(store: &str, path: &str) -> Vec<(i64, String, i64, bool)> {
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_ms();
    let mut by: Vec<(i64, String, i64, bool)> = Vec::new();
    for e in m.values().filter(|e| e.of(store, path) && now.saturating_sub(e.last) <= IDLE_MS && e.orphan.is_none()) {
        let since = (e.started / 1000) as i64;
        let view = e.view || !e.write;
        match by.iter_mut().find(|x| x.0 == e.user_id) {
            Some(x) => {
                x.2 = x.2.min(since);
                x.3 &= view;
            }
            None => by.push((e.user_id, e.user.clone(), since, view)),
        }
    }
    by.sort_by_key(|x| x.2);
    by
}

/// The same as [`locks::Editor`]s: the ones editing, not only looking.
pub fn editors(store: &str, path: &str) -> Vec<crate::osada1::locks::Editor> {
    open_now(store, path).into_iter().filter(|x| !x.3).map(|(user_id, user, since, _)| crate::osada1::locks::Editor { user_id, user, since }).collect()
}

/// A lock was taken or ended on the file (Round 40): everyone with it open hears (`lock`; null when
/// it ended), and their editor turns read only or back.
pub fn lock_changed(store: &str, path: &str, lock: Option<&crate::osada1::locks::Lock>) {
    let m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    for (k, e) in m.iter().filter(|(_, e)| e.of(store, path)) {
        if let Some(c) = &e.conn {
            crate::osada1::live::send(c, e.user_id, "lock", &json!({ "edit": k, "lock": lock.map(|l| l.json(e.user_id)) }));
        }
    }
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
    /// The browser's live stream, new or again (Round 31).
    #[serde(default)]
    conn: Option<String>,
    /// Where in the file it is now; null: nowhere in particular.
    #[serde(default)]
    place: Option<Value>,
}

async fn alive(user: User, Json(req): Json<IdReq>) -> Json<Value> {
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    let mut moved = false;
    let known = match m.get_mut(&req.id) {
        Some(e) if e.user_id == user.id => {
            e.last = now_ms();
            if let Some(c) = req.conn.filter(|c| e.conn.as_ref() != Some(c) && crate::osada1::live::known(c, user.id)) {
                e.conn = Some(c);
                e.orphan = None;
                moved = true;
            }
            if let Some(p) = req.place.filter(|p| p.to_string().len() <= PLACE_MAX) {
                let p = if p.is_null() { None } else { Some(p) };
                if e.place != p {
                    e.place = p;
                    moved = true;
                }
            }
            true
        }
        _ => false,
    };
    if moved {
        if let Some(e) = m.get(&req.id) {
            tell_who(&m, &e.store, &e.path);
        }
    }
    // who else has it open (Round 29: the office shows them)
    let who = if known { who_of(&m, &req.id) } else { Vec::new() };
    Json(json!({ "known": known, "who": who }))
}

/// As the page goes away: a beacon (text/plain, no x-shelf; the session cookie, SameSite=Lax, only
/// comes with it from osada's own pages).
async fn close(user: User, body: String) -> Json<Value> {
    let Ok(req) = serde_json::from_str::<IdReq>(&body) else { return Json(json!({})) };
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    if m.get(&req.id).is_some_and(|e| e.user_id == user.id) {
        if let Some(e) = m.remove(&req.id) {
            line("close", &e, None);
            tell_who(&m, &e.store, &e.path);
        }
        drop(m);
        crate::osada1::rooms::left(&req.id);
    }
    Json(json!({}))
}

/// A save or reload of `path` (in `store`) by `user` with the editor's id in `headers`: counted
/// in its editing (true), or not one (false: the caller writes its line).
pub fn within(headers: &HeaderMap, user: &User, store: &str, path: &str, saved: Option<u64>) -> bool {
    let Some(id) = headers.get("x-edit-id").and_then(|v| v.to_str().ok()) else { return false };
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    match m.get_mut(id) {
        Some(e) if e.user_id == user.id && e.of(store, path) => {
            e.last = now_ms();
            if let Some(b) = saved {
                e.saves += 1;
                e.bytes = b;
            }
            true
        }
        _ => false,
    }
}

/// A browser's live stream ended (live.rs): its editings wait for their tabs to say the new one.
pub fn conn_gone(conn: &str) {
    let now = now_ms();
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    for e in m.values_mut().filter(|e| e.conn.as_deref() == Some(conn)) {
        e.conn = None;
        e.orphan = Some(now);
    }
}

/// The editings to close at `now`: nobody heard of them for a while, or their stream went and they
/// did not come back.
fn gone_ids(m: &HashMap<String, Edit>, now: u64) -> Vec<String> {
    m.iter()
        .filter(|(_, e)| now.saturating_sub(e.last) > IDLE_MS || e.orphan.is_some_and(|t| now.saturating_sub(t) > ORPHAN_MS))
        .map(|(k, _)| k.clone())
        .collect()
}

/// Closes the editings that went (every 5 s).
pub async fn sweep() {
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    loop {
        tick.tick().await;
        let now = now_ms();
        let mut left = Vec::new();
        let gone: Vec<(Edit, bool)> = {
            let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
            let ids = gone_ids(&m, now);
            left.clone_from(&ids);
            let gone: Vec<(Edit, bool)> = ids.into_iter().filter_map(|k| m.remove(&k)).map(|e| { let o = e.orphan.is_some(); (e, o) }).collect();
            for (e, _) in &gone {
                tell_who(&m, &e.store, &e.path);
            }
            gone
        };
        for id in left {
            crate::osada1::rooms::left(&id);
        }
        for (e, orphan) in gone {
            line("close", &e, Some(if orphan { "its tab went (no live stream)" } else { "the page went away" }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(uid: i64, user: &str, path: &str, started: u64, view: bool) -> Edit {
        Edit { user_id: uid, user: user.into(), owner: 1, mount: None, store: "u1".into(), path: path.into(), started, last: started, saves: 0, bytes: 0, sid: None, client: None, view, conn: None, tag: format!("t{started}"), place: None, orphan: None, write: !view }
    }

    #[test]
    fn who_has_a_file_open() {
        let mut m = HashMap::new();
        m.insert("a".to_string(), e(1, "alice", "doc.ods", 10, false));
        m.insert("a2".to_string(), e(1, "alice", "doc.ods", 5, true));
        m.insert("b".to_string(), e(2, "bob", "doc.ods", 20, true));
        m.insert("c".to_string(), e(3, "carol", "other.ods", 1, false));
        let w = who_of(&m, "b");
        assert_eq!(w.len(), 2, "{w:?}");
        // the earliest first; one line a person, their windows counted; editing if any window edits
        assert_eq!(w[0]["user"], "alice");
        assert_eq!(w[0]["windows"], 2);
        assert_eq!(w[0]["since"], 5);
        assert_eq!(w[0]["view"], false);
        assert_eq!(w[0]["me"], false);
        assert_eq!(w[1]["user"], "bob");
        assert_eq!(w[1]["me"], true);
        assert_eq!(w[1]["view"], true);
        assert!(who_of(&m, "nobody").is_empty());
        // Round 31: each person's tabs, the asker's own marked
        assert_eq!(w[0]["tabs"].as_array().unwrap().len(), 2);
        assert_eq!(w[0]["tabs"][0]["tag"], "t5");
        assert_eq!(w[1]["tabs"][0]["here"], true);
        assert_eq!(w[0]["tabs"][0]["here"], false);
    }

    #[test]
    fn tabs_whose_stream_went_and_did_not_come_back_are_closed() {
        let mut m = HashMap::new();
        let mut a = e(1, "alice", "o.ods", 1000, false);
        a.last = 100_000;
        a.orphan = Some(90_000);
        let mut b = e(1, "alice", "o.ods", 1000, false);
        b.last = 100_000;
        m.insert("a".to_string(), a);
        m.insert("b".to_string(), b);
        // within the wait: kept; past it: a goes, b (on a stream) stays
        assert!(gone_ids(&m, 100_000).is_empty());
        assert_eq!(gone_ids(&m, 106_000), vec!["a".to_string()]);
        // nobody heard of b for three minutes: it goes too
        assert_eq!(gone_ids(&m, 100_000 + IDLE_MS + 1).len(), 2);
    }

    #[tokio::test]
    async fn the_others_hear_at_once() {
        use crate::osada1::live;
        let (ca, mut ra) = live::test_stream(101);
        let (cb, mut rb) = live::test_stream(102);
        {
            let mut m = EDITS.lock().unwrap();
            let mut a = e(101, "alice", "live-test.ods", 1, false);
            a.store = "u77".into();
            a.conn = Some(ca.clone());
            let mut b = e(102, "bob", "live-test.ods", 2, true);
            b.store = "u77".into();
            b.conn = Some(cb.clone());
            b.place = Some(json!({ "sheet": "Sheet1", "cell": "B5" }));
            m.insert("ea".into(), a);
            m.insert("eb".into(), b);
            tell_who(&m, "u77", "live-test.ods");
        }
        let got = ra.recv().await.unwrap();
        assert!(got.starts_with("event: who
"), "{got}");
        let v: Value = serde_json::from_str(got.lines().nth(1).unwrap().trim_start_matches("data: ")).unwrap();
        assert_eq!(v["edit"], "ea");
        assert_eq!(v["who"][1]["tabs"][0]["place"]["cell"], "B5");
        rb.recv().await.unwrap();
        // alice saved: bob hears, alice's own editing does not
        let alice = User { id: 101, username: "alice".into(), admin: false, cidrs: String::new() };
        changed("u77", "live-test.ods", "\"9-9-9\"", &alice, Some("ea"));
        let got = rb.recv().await.unwrap();
        assert!(got.starts_with("event: saved
") && got.contains("\"edit\":\"eb\"") && got.contains("alice"), "{got}");
        assert!(ra.try_recv().is_err());
        rendered("u77", "live-test.ods", "\"9-9-9\"");
        commented("u77", "live-test.ods", &json!({ "op": "c1" }));
        assert!(ra.recv().await.unwrap().starts_with("event: rendition\n"));
        let got = rb.recv().await.unwrap();
        assert!(got.starts_with("event: rendition\n"), "{got}");
        assert!(ra.recv().await.unwrap().contains("\"op\":\"c1\""));
        assert!(rb.recv().await.unwrap().starts_with("event: comments\n"));
        assert!(editing("ea", 101, "u77", "live-test.ods") && !editing("eb", 102, "u77", "live-test.ods") && !editing("ea", 102, "u77", "live-test.ods"));
        let mut m = EDITS.lock().unwrap();
        m.remove("ea");
        m.remove("eb");
    }
}
