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

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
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
/// Open at once per person, at most.
const PER_USER: usize = 50;

struct Edit {
    user_id: i64,
    user: String,
    owner: i64,
    mount: Option<i64>,
    path: String,
    started: u64,
    last: u64,
    saves: u64,
    bytes: u64,
    sid: Option<String>,
    client: Option<String>,
    /// Only looking (the office opened read only), not editing (Round 29).
    view: bool,
}

static EDITS: LazyLock<Mutex<HashMap<String, Edit>>> = LazyLock::new(Mutex::default);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/edit/open", post(open)).route("/api/edit/alive", post(alive)).route("/api/edit/close", post(close))
}

fn line(op: &str, e: &Edit, why: Option<&str>) {
    let p = format!("/{}", e.path.trim_start_matches('/'));
    let secs = now_ms().saturating_sub(e.started) / 1000;
    let mut ev = json!({
        "op": op, "user": e.user, "path": p, "how": if e.view { "viewer" } else { "editor" }, "owner": e.owner, "mount": e.mount,
        "sid": e.sid, "client": e.client,
    });
    if op == "close" {
        ev["saves"] = json!(e.saves);
        ev["bytes"] = json!(e.bytes);
        ev["secs"] = json!(secs);
        if let Some(w) = why {
            ev["why"] = json!(w);
        }
    }
    crate::logstore::record("files", 1, ev);
}

#[derive(Deserialize)]
struct OpenReq {
    loc: String,
    path: String,
    #[serde(default)]
    view: bool,
}

async fn open(State(app): State<Arc<App>>, user: User, Json(req): Json<OpenReq>) -> Res<Json<Value>> {
    let t = files::resolve(&app, &user, &req.loc, &req.path).await?;
    if t.path.is_root() {
        return Err(AppError::bad("no file"));
    }
    let r = crate::activity::current();
    let id = crypto::random_token(16);
    let now = now_ms();
    let e = Edit { user_id: user.id, user: user.username.clone(), owner: t.owner, mount: t.mount, path: t.path.to_string(), started: now, last: now, saves: 0, bytes: 0, sid: r.sid, client: r.client, view: req.view };
    line("open", &e, None);
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    if m.values().filter(|x| x.user_id == user.id).count() >= PER_USER {
        // the oldest of theirs goes
        if let Some(k) = m.iter().filter(|(_, x)| x.user_id == user.id).min_by_key(|(_, x)| x.last).map(|(k, _)| k.clone()) {
            if let Some(old) = m.remove(&k) {
                line("close", &old, Some("too many open"));
            }
        }
    }
    m.insert(id.clone(), e);
    let who = who_of(&m, &id);
    Ok(Json(json!({ "id": id, "who": who })))
}

/// Who has the file of edit `id` open (Round 29), the editor itself too: each person once, with
/// since when, whether only looking, how many windows, and which is the asker.
fn who_of(m: &HashMap<String, Edit>, id: &str) -> Vec<Value> {
    let Some(me) = m.get(id) else { return Vec::new() };
    let mut by: Vec<(i64, String, u64, bool, u32)> = Vec::new();
    for e in m.values().filter(|e| e.owner == me.owner && e.mount == me.mount && e.path == me.path) {
        match by.iter_mut().find(|x| x.0 == e.user_id) {
            Some(x) => {
                x.2 = x.2.min(e.started);
                x.3 &= e.view;
                x.4 += 1;
            }
            None => by.push((e.user_id, e.user.clone(), e.started, e.view, 1)),
        }
    }
    by.sort_by_key(|x| x.2);
    by.into_iter()
        .map(|(uid, user, since, view, windows)| json!({ "user": user, "since": since, "view": view, "windows": windows, "me": uid == me.user_id }))
        .collect()
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn alive(user: User, Json(req): Json<IdReq>) -> Json<Value> {
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    let known = match m.get_mut(&req.id) {
        Some(e) if e.user_id == user.id => {
            e.last = now_ms();
            true
        }
        _ => false,
    };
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
        }
    }
    Json(json!({}))
}

/// A save or reload of `path` (owner, mount) by `user` with the editor's id in `headers`: counted
/// in its editing (true), or not one (false: the caller writes its line).
pub fn within(headers: &HeaderMap, user: &User, owner: i64, mount: Option<i64>, path: &str, saved: Option<u64>) -> bool {
    let Some(id) = headers.get("x-edit-id").and_then(|v| v.to_str().ok()) else { return false };
    let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    match m.get_mut(id) {
        Some(e) if e.user_id == user.id && e.owner == owner && e.mount == mount && e.path == path => {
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

/// Closes the editings nobody heard of for a while (every minute).
pub async fn sweep() {
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    loop {
        tick.tick().await;
        let now = now_ms();
        let gone: Vec<Edit> = {
            let mut m = EDITS.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = m.iter().filter(|(_, e)| now.saturating_sub(e.last) > IDLE_MS).map(|(k, _)| k.clone()).collect();
            ids.into_iter().filter_map(|k| m.remove(&k)).collect()
        };
        for e in gone {
            line("close", &e, Some("the page went away"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(uid: i64, user: &str, path: &str, started: u64, view: bool) -> Edit {
        Edit { user_id: uid, user: user.into(), owner: 1, mount: None, path: path.into(), started, last: started, saves: 0, bytes: 0, sid: None, client: None, view }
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
    }
}
