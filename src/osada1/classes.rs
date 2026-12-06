//! Classification of files and folders (Round 47): "For internal use" < restricted < confidential.
//!
//! Kept by storage (files::store_of: `u<owner>`, `m<mount>`, `g<group>`) and path. A folder's
//! applies to everything in it: an item is the highest of its own and its folders'. Each level
//! keeps the rules of the ones below it:
//! - internal: no public links;
//! - restricted: named people only (here, or of federated instances): not everyone, no links;
//! - confidential: named people of this instance only.
//!
//! Checked when a share or link is made and again on every use of one (a link made before the
//! file was classified stops working; lowered again, it works again); what a folder shared that
//! way holds above it is left out of its lists. Anyone who may change an item raises it; its owner
//! (for a group's folder who set it), or an admin, lowers or removes it. The files log says the
//! level of every line, and opens of restricted / confidential files are logged whatever the
//! files log's level (logstore::set_classified).

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock, RwLock},
    time::Duration,
};

use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::osada1::{
    auth::User,
    db::{now, Db},
    error::{AppError, Res},
    files::{self, Target},
    App,
};

pub const NONE: u8 = 0;
pub const INTERNAL: u8 = 1;
pub const RESTRICTED: u8 = 2;
pub const CONFIDENTIAL: u8 = 3;
const NAMES: [&str; 4] = ["", "internal", "restricted", "confidential"];

/// The highest level each way of reaching an item lets through.
pub const BY_LINK: u8 = NONE;
pub const BY_EVERYONE: u8 = INTERNAL;
pub const BY_FEDERATION: u8 = RESTRICTED;
pub const BY_NAME: u8 = CONFIDENTIAL;

pub fn name(l: u8) -> &'static str {
    NAMES.get(l as usize).copied().unwrap_or("")
}

pub fn parse(s: &str) -> Option<u8> {
    match s.trim() {
        "" | "none" => Some(NONE),
        "internal" => Some(INTERNAL),
        "restricted" => Some(RESTRICTED),
        "confidential" => Some(CONFIDENTIAL),
        _ => None,
    }
}

/// Every classified item, by storage then path ("/a/b"); read again from the database every few
/// seconds (another files node may have changed it) and at once after a change here.
static CACHE: RwLock<Option<HashMap<String, HashMap<String, u8>>>> = RwLock::new(None);
static DB: OnceLock<Arc<Db>> = OnceLock::new();

fn norm(path: &str) -> String {
    let t = path.trim_matches('/');
    if t.is_empty() {
        "/".into()
    } else {
        format!("/{t}")
    }
}

fn load(db: &Db) {
    let rows: Vec<(String, String, u8)> = {
        let c = db.raw();
        let Ok(mut st) = c.prepare("SELECT store, path, level FROM classes") else { return };
        let Ok(it) = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))) else { return };
        it.filter_map(Result::ok).collect()
    };
    let mut m: HashMap<String, HashMap<String, u8>> = HashMap::new();
    for (s, p, l) in rows {
        m.entry(s).or_default().insert(norm(&p), l);
    }
    *CACHE.write().unwrap_or_else(|e| e.into_inner()) = Some(m);
}

/// Started with osada: the levels known, and kept fresh.
pub fn start(app: &Arc<App>) {
    let db = app.db.clone();
    let _ = DB.set(db.clone());
    load(&db);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(10));
        loop {
            tick.tick().await;
            let d = db.clone();
            let _ = tokio::task::spawn_blocking(move || load(&d)).await;
        }
    });
}

/// An item's level and where it comes from (its own path, or the folder it is in that gives it).
pub fn level_at(store: &str, path: &str) -> (u8, Option<String>) {
    let g = CACHE.read().unwrap_or_else(|e| e.into_inner());
    let Some(m) = g.as_ref().and_then(|m| m.get(store)) else { return (NONE, None) };
    let p = norm(path);
    let mut best = (NONE, None);
    let mut cur = String::new();
    let mut check = |at: &str| {
        if let Some(l) = m.get(at) {
            if *l > best.0 {
                best = (*l, Some(at.to_string()));
            }
        }
    };
    check("/");
    for seg in p.split('/').filter(|s| !s.is_empty()) {
        cur.push('/');
        cur.push_str(seg);
        check(&cur);
    }
    best
}

pub fn level(store: &str, path: &str) -> u8 {
    level_at(store, path).0
}

/// The highest level of anything in a folder (itself and its folders included).
pub fn highest_within(store: &str, path: &str) -> u8 {
    let own = level(store, path);
    let g = CACHE.read().unwrap_or_else(|e| e.into_inner());
    let Some(m) = g.as_ref().and_then(|m| m.get(store)) else { return own };
    let p = norm(path);
    let pre = if p == "/" { "/".to_string() } else { format!("{p}/") };
    m.iter().filter(|(k, _)| k.starts_with(&pre)).map(|(_, l)| *l).max().unwrap_or(NONE).max(own)
}

/// An item's own level (not its folders').
pub fn own(store: &str, path: &str) -> u8 {
    let g = CACHE.read().unwrap_or_else(|e| e.into_inner());
    g.as_ref().and_then(|m| m.get(store)).and_then(|m| m.get(&norm(path))).copied().unwrap_or(NONE)
}

/// Whether what `t` points at may be reached a way that lets `ceiling` through.
pub fn check(t: &Target, ceiling: u8) -> Res<()> {
    let l = level(&files::store_of(t), &t.path.to_string());
    if l > ceiling {
        return Err(AppError::new(axum::http::StatusCode::FORBIDDEN, format!("{} file: not reachable this way", name(l))));
    }
    Ok(())
}

/// Entries of a folder listing (each with a `name`) that a way with `ceiling` may see; each gets
/// its `class`.
pub fn mark_list(store: &str, dir: &str, list: Vec<Value>, ceiling: u8) -> Vec<Value> {
    let d = norm(dir);
    list.into_iter()
        .filter_map(|mut v| {
            let n = v["name"].as_str().unwrap_or_default();
            let p = if d == "/" { format!("/{n}") } else { format!("{d}/{n}") };
            let l = level(store, &p);
            if l > ceiling {
                return None;
            }
            if l > NONE {
                v["class"] = json!(name(l));
            }
            Some(v)
        })
        .collect()
}

fn reload_now() {
    if let Some(db) = DB.get() {
        load(db);
    }
}

/// An item moved within its storage: its classification and its contents' go along.
pub fn moved(app: &App, store: &str, from: &str, to: &str) {
    let (f, t) = (norm(from), norm(to));
    let _ = app.db.with(|c| {
        c.execute(
            "UPDATE classes SET path = ?1 || substr(path, length(?2) + 1)
             WHERE store = ?3 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')",
            params![t, f, store],
        )
    });
    reload_now();
}

/// An item deleted: its classification and its contents' with it.
pub fn removed(app: &App, store: &str, path: &str) {
    let p = norm(path);
    let _ = app.db.with(|c| c.execute("DELETE FROM classes WHERE store = ?1 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')", params![store, p]));
    reload_now();
}

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/class", get(get_class).post(set_class))
}

#[derive(Deserialize)]
struct ItemQ {
    loc: String,
    path: String,
}

/// Whether `user` may lower or remove the item's own level.
fn may_lower(app: &App, user: &User, t: &Target, store: &str, path: &str) -> bool {
    if user.admin {
        return true;
    }
    if t.group.is_some() {
        let by: Option<i64> = app.db.opt(|c| c.query_row("SELECT by_id FROM classes WHERE store = ?1 AND path = ?2", params![store, path], |r| r.get(0))).ok().flatten().flatten();
        return by == Some(user.id);
    }
    t.owner == user.id
}

fn describe(app: &App, user: &User, t: &Target) -> Value {
    let store = files::store_of(t);
    let path = norm(&t.path.to_string());
    let (l, from) = level_at(&store, &path);
    let mine = own(&store, &path);
    // where a folder that gives it is, as the person sees it (inside what they reach), else just its name
    let from_rel = from.filter(|f| *f != path).map(|f| {
        let r = crate::osada1::vfs::RelPath::parse(&f).ok();
        match r.as_ref().and_then(|r| r.strip_prefix(&t.root)) {
            Some(rel) => rel.to_string(),
            None => r.and_then(|r| r.name().map(str::to_string)).unwrap_or(f),
        }
    });
    json!({
        "class": name(l), "own": name(mine), "from": from_rel, "write": t.write,
        "may_lower": may_lower(app, user, t, &store, &path),
    })
}

async fn get_class(State(app): State<Arc<App>>, user: User, Query(q): Query<ItemQ>) -> Res<Json<Value>> {
    let t = files::resolve(&app, &user, &q.loc, &q.path).await?;
    Ok(Json(describe(&app, &user, &t)))
}

#[derive(Deserialize)]
struct SetReq {
    loc: String,
    path: String,
    /// "", "internal", "restricted", "confidential"
    class: String,
}

/// What a level stops for an item: links, everyone's share, other instances' shares on it, on a
/// folder it is in, or on anything in it.
fn stops(app: &App, t: &Target, level: u8) -> Vec<String> {
    let path = norm(&t.path.to_string());
    let rel = "(path = ?1 OR substr(?1, 1, length(path) + 1) = path || '/' OR substr(path, 1, length(?1) + 1) = ?1 || '/')";
    let count = |sql: String, p: &[&dyn rusqlite::ToSql]| -> i64 { app.db.opt(|c| c.query_row(&sql, p, |r| r.get(0))).ok().flatten().unwrap_or(0) };
    let (links, every, fed) = match &t.group {
        Some(g) => (
            count(format!("SELECT count(*) FROM group_links WHERE group_id = ?2 AND {rel}"), &[&path, g]),
            count(format!("SELECT count(*) FROM everyone_shares WHERE group_id = ?2 AND {rel}"), &[&path, g]),
            0,
        ),
        None => {
            let m = t.mount.unwrap_or(0);
            (
                count(format!("SELECT count(*) FROM links WHERE owner_id = ?2 AND IFNULL(mount_id, 0) = ?3 AND {rel}"), &[&path, &t.owner, &m]),
                count(format!("SELECT count(*) FROM everyone_shares WHERE group_id IS NULL AND owner_id = ?2 AND IFNULL(mount_id, 0) = ?3 AND {rel}"), &[&path, &t.owner, &m]),
                count(format!("SELECT count(*) FROM fed_out WHERE owner_id = ?2 AND IFNULL(mount_id, 0) = ?3 AND {rel}"), &[&path, &t.owner, &m]),
            )
        }
    };
    let mut out = Vec::new();
    if level > BY_LINK && links > 0 {
        out.push("links".to_string());
    }
    if level > BY_EVERYONE && every > 0 {
        out.push("everyone".to_string());
    }
    if level > BY_FEDERATION && fed > 0 {
        out.push("federated".to_string());
    }
    out
}

async fn set_class(State(app): State<Arc<App>>, user: User, Json(req): Json<SetReq>) -> Res<Json<Value>> {
    let level = parse(&req.class).ok_or_else(|| AppError::bad("no such classification"))?;
    let t = files::resolve(&app, &user, &req.loc, &req.path).await?;
    if t.path.is_root() {
        return Err(AppError::bad("classify a folder or file, not the whole location"));
    }
    t.backend.stat(&t.path).await?;
    let store = files::store_of(&t);
    let path = norm(&t.path.to_string());
    let cur = own(&store, &path);
    if level > cur && !t.write {
        return Err(AppError::new(axum::http::StatusCode::FORBIDDEN, "only those who may change it classify it"));
    }
    if level < cur && !may_lower(&app, &user, &t, &store, &path) {
        return Err(AppError::new(axum::http::StatusCode::FORBIDDEN, "only its owner (or an admin) lowers or removes its classification"));
    }
    if level != cur {
        app.db.with(|c| {
            if level == NONE {
                c.execute("DELETE FROM classes WHERE store = ?1 AND path = ?2", params![store, path])
            } else {
                c.execute(
                    "INSERT INTO classes (store, path, level, by_id, set_at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (store, path) DO UPDATE SET level = excluded.level, by_id = excluded.by_id, set_at = excluded.set_at",
                    params![store, path, level, user.id, now()],
                )
            }
        })?;
        reload_now();
        crate::activity::record(
            1,
            "files",
            "classified",
            &user.username,
            &path,
            json!(if level == NONE { format!("not classified (was {})", name(cur)) } else { format!("{} (was {})", name(level), if cur == NONE { "none" } else { name(cur) }) }),
            Some(&req.loc),
        );
    }
    let mut out = describe(&app, &user, &t);
    out["stops"] = json!(stops(&app, &t, level.max(level_at(&store, &path).0)));
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_gives_its_level_to_what_is_in_it() {
        let mut m = HashMap::new();
        let mut s = HashMap::new();
        s.insert("/a".to_string(), RESTRICTED);
        s.insert("/a/b/c.txt".to_string(), INTERNAL);
        s.insert("/x/y.txt".to_string(), CONFIDENTIAL);
        m.insert("u9".to_string(), s);
        *CACHE.write().unwrap() = Some(m);
        assert_eq!(level_at("u9", "/a/b/c.txt"), (RESTRICTED, Some("/a".into())));
        assert_eq!(level("u9", "a/b"), RESTRICTED);
        assert_eq!(level("u9", "/ab"), NONE);
        assert_eq!(level("u9", "/x/y.txt"), CONFIDENTIAL);
        assert_eq!(level("u9", "/x"), NONE);
        assert_eq!(highest_within("u9", "/x"), CONFIDENTIAL);
        assert_eq!(highest_within("u9", "/"), CONFIDENTIAL);
        assert_eq!(own("u9", "/a/b/c.txt"), INTERNAL);
        assert_eq!(level("u8", "/a"), NONE);
        let l = mark_list("u9", "/x", vec![json!({"name": "y.txt"}), json!({"name": "z.txt"})], BY_EVERYONE);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0]["name"], "z.txt");
        let l = mark_list("u9", "/x", vec![json!({"name": "y.txt"})], BY_NAME);
        assert_eq!(l[0]["class"], "confidential");
        assert_eq!(parse("restricted"), Some(RESTRICTED));
        assert_eq!(parse("secret"), None);
    }
}
