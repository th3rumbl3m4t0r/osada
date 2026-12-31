//! Comments on office files (Round 32). A file's comments are in the file itself (Word's,
//! LibreOffice's, Excel's notes, PowerPoint's), so that every program shows them. osada's file page
//! shows them from the ready-made view (renditions.rs: its `json` part lists them, the PDF has
//! where they are), without LibreOffice. A comment made there (on a phone too) cannot go into the
//! file at once: the server does not run LibreOffice. It waits here, in a small queue per file,
//! shown to everyone at once beside the file's own, until a LibreOffice that edits the file takes
//! it in and saves:
//!
//! - `GET /api/comments/<loc>/<path>`: `{etag, ops, may}`, the comments waiting (and the ones taken
//!   in whose view is not made yet); with `?people=1` also who may be mentioned (who can open it).
//! - `POST /api/comments/<loc>/<path>` `{kind, text, anchor, target, mentions}`: a new comment
//!   (`add`, with where: a page and the text it is on, a cell, a place on a slide), an answer
//!   (`reply` to `target`: a comment's key in the view, or a waiting comment's id), and for those who
//!   may change the file `resolve`, `reopen`, `delete`. Anyone who can open the file may comment.
//!   A waiting comment of one's own can be taken back (`delete`).
//! - `POST /api/comments/claim {edit, loc, path}`: an office editing the file takes the waiting
//!   ones (for a minute: another editing of the same file gets the rest), puts them into the
//!   document, and saves with `x-comments: <ids>`: they are marked as in the file at that version
//!   (files.rs calls `saved`). When the next view of the file is made (`rendered`), they go from the
//!   queue: the view has them. The Craft editors (Round 62), whose document is several people's and
//!   saved by any of them, say so with `POST /api/comments/taken {edit, loc, path, done}` instead,
//!   once the file has it.
//!
//! Everyone with the file open hears each change at once (`comments`, live.rs via edits.rs).
//! `@name` in a comment tells that person, when they can open the file: at once in osada
//! (`mention`) and by mail when the one who wrote it has a mailbox here.
//!
//! On disk: `<data>/comments/<store>/<sha256 of the path>.json`.

use std::{
    collections::HashMap,
    path::{Path as FsPath, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};

use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::osada1::{
    auth::User,
    crypto,
    error::{AppError, Res},
    files::{self, store_of, Target},
    App,
};

/// A comment's text, at most (characters).
const TEXT_MAX: usize = 10_000;
/// Where a comment is (as JSON), at most.
const ANCHOR_MAX: usize = 2_000;
/// Waiting for one file, at most.
const OPS_MAX: usize = 1_000;
/// An editing that took waiting comments has this long to save them.
const CLAIM_MS: u64 = 60_000;
/// People mentioned in one comment, at most.
const MENTIONS_MAX: usize = 20;

const KINDS: &[&str] = &["add", "reply", "resolve", "reopen", "delete"];

/// A comment made outside LibreOffice, or what was done to one, waiting to go into the file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Op {
    pub id: String,
    pub kind: String,
    /// The account, and their name as people see it.
    pub by: String,
    pub name: String,
    /// When (ms since 1970).
    pub at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Where (`add`): `{page, quote, before, after, rect}` in a text, `{sheet, cell}`, `{page, x, y}`
    /// on a slide (millimetres).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Value>,
    /// Which comment (`reply`, `resolve`, `reopen`, `delete`): its key in the view, or a waiting
    /// one's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
    /// In the file since this version (its etag).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied: Option<String>,
    /// Its key in the file once there (answers to it that still wait name it so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct Queue {
    path: String,
    ops: Vec<Op>,
}

/// One change of a queue at a time.
static LOCK: Mutex<()> = Mutex::new(());
/// Waiting ones an editing took: op id → (edit id, until when).
static CLAIMS: LazyLock<Mutex<HashMap<String, (String, u64)>>> = LazyLock::new(Mutex::default);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/comments/claim", post(claim))
        .route("/api/comments/taken", post(taken))
        .route("/api/comments/{loc}", get(list).post(add))
        // (a file that is itself what is shared)
        .route("/api/comments/{loc}/", get(list).post(add))
        .route("/api/comments/{loc}/{*path}", get(list).post(add))
}

/// The queue's file for a file.
fn file_of(data: &FsPath, store: &str, path: &str) -> PathBuf {
    let h = Sha256::digest(path.as_bytes());
    data.join("comments").join(store).join(format!("{}.json", hex::encode(&h[..16])))
}

fn load(f: &FsPath) -> Queue {
    std::fs::read(f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn store(f: &FsPath, q: &Queue) -> Res<()> {
    let io = |e: std::io::Error| AppError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    if q.ops.is_empty() {
        let _ = std::fs::remove_file(f);
        return Ok(());
    }
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(io)?;
    }
    let tmp = f.with_extension(format!("tmp{}", crypto::random_token(4)));
    std::fs::write(&tmp, serde_json::to_vec(q).map_err(|e| AppError::bad(e.to_string()))?).map_err(io)?;
    std::fs::rename(&tmp, f).map_err(io)
}

fn loc_sub(p: &HashMap<String, String>) -> (String, String) {
    (p.get("loc").cloned().unwrap_or_default(), p.get("path").cloned().unwrap_or_default())
}

/// Someone's name as people see it (the directory's), else their account's.
fn display_of(app: &App, username: &str) -> String {
    crate::osada1::users::find_person(app, username).map(|p| p.display).filter(|d| !d.trim().is_empty()).unwrap_or_else(|| username.to_string())
}

/// A path's segments for a URL.
fn url_path(segs: &str) -> String {
    segs.split('/')
        .filter(|s| !s.is_empty())
        .map(|s| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

/// One who can open the file: their account, and where it is for them (location and path).
#[derive(Debug, Clone, PartialEq)]
struct Person {
    id: i64,
    username: String,
    loc: String,
    sub: String,
}

/// Who can open the file (whom a comment may mention): its owner, and those it is shared with, each
/// with its place for them. A group's folder: its members are not listed here (yet).
fn people_of(app: &App, t: &Target) -> Vec<Person> {
    if t.group.is_some() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let path = t.path.to_string();
    let owner: Option<String> = app.db.opt(|c| c.query_row("SELECT username FROM users WHERE id = ?1 AND disabled = 0", [t.owner], |r| r.get(0))).ok().flatten();
    if let Some(u) = owner {
        let loc = t.mount.map_or_else(|| "home".to_string(), |m| format!("m{m}"));
        out.push(Person { id: t.owner, username: u, loc, sub: path.clone() });
    }
    let rows: Vec<(i64, i64, String, String, bool)> = app
        .db
        .with(|c| {
            let mut st = c.prepare(
                "SELECT s.id, s.recipient_id, u.username, s.path, s.is_dir FROM shares s JOIN users u ON u.id = s.recipient_id
                 WHERE s.owner_id = ?1 AND IFNULL(s.mount_id, 0) = ?2 AND u.disabled = 0",
            )?;
            let v = st.query_map(rusqlite::params![t.owner, t.mount.unwrap_or(0)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<Vec<_>>>();
            v
        })
        .unwrap_or_default();
    for (sid, uid, username, spath, is_dir) in rows {
        let Ok(root) = crate::osada1::vfs::RelPath::parse(&spath) else { continue };
        let Some(rest) = t.path.strip_prefix(&root) else { continue };
        if !is_dir && !rest.is_root() {
            continue;
        }
        if out.iter().any(|p: &Person| p.id == uid) {
            continue;
        }
        out.push(Person { id: uid, username, loc: format!("s{sid}"), sub: if rest.is_root() { String::new() } else { rest.to_string() } });
    }
    out
}

#[derive(Deserialize)]
struct ListQ {
    #[serde(default)]
    people: Option<String>,
}

async fn list(State(app): State<Arc<App>>, user: User, Path(p): Path<HashMap<String, String>>, Query(q): Query<ListQ>) -> Res<Json<Value>> {
    let (loc, sub) = loc_sub(&p);
    let t = files::resolve(&app, &user, &loc, &sub).await?;
    let e = t.backend.stat(&t.path).await?;
    if e.is_dir {
        return Err(AppError::bad("a folder"));
    }
    let f = file_of(&app.cfg.data, &store_of(&t), &t.path.to_string());
    let ops = {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load(&f).ops
    };
    let mut out = json!({
        "etag": e.etag(), "ops": ops,
        "may": { "comment": true, "resolve": t.write },
        "me": { "user": user.username, "name": display_of(&app, &user.username) },
    });
    if q.people.is_some() {
        let people: Vec<Value> = people_of(&app, &t).into_iter().map(|p| json!({ "user": p.username, "name": display_of(&app, &p.username) })).collect();
        out["people"] = json!(people);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct AddReq {
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    anchor: Option<Value>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    mentions: Vec<String>,
}

/// What a request may become: checked, or why not.
fn check(req: &AddReq, write: bool) -> Result<(), String> {
    if !KINDS.contains(&req.kind.as_str()) {
        return Err("no such kind of comment change".into());
    }
    let text = req.text.trim();
    if matches!(req.kind.as_str(), "add" | "reply") && text.is_empty() {
        return Err("an empty comment".into());
    }
    if req.text.chars().count() > TEXT_MAX {
        return Err(format!("a comment of more than {TEXT_MAX} characters"));
    }
    if req.kind == "add" {
        match &req.anchor {
            Some(a) if a.is_object() && a.to_string().len() <= ANCHOR_MAX => {}
            _ => return Err("where in the file is it?".into()),
        }
    } else if req.target.as_deref().is_none_or(|t| t.is_empty() || t.len() > 200) {
        return Err("which comment?".into());
    }
    if matches!(req.kind.as_str(), "resolve" | "reopen") && !write {
        return Err("only those who may change the file resolve comments".into());
    }
    Ok(())
}

async fn add(State(app): State<Arc<App>>, user: User, Path(p): Path<HashMap<String, String>>, Json(req): Json<AddReq>) -> Res<Json<Value>> {
    let (loc, sub) = loc_sub(&p);
    let t = files::resolve(&app, &user, &loc, &sub).await?;
    let e = t.backend.stat(&t.path).await?;
    if e.is_dir {
        return Err(AppError::bad("a folder"));
    }
    check(&req, t.write).map_err(AppError::bad)?;
    let (st, path) = (store_of(&t), t.path.to_string());
    let f = file_of(&app.cfg.data, &st, &path);
    let name = display_of(&app, &user.username);
    // the people it mentions who can open the file (the rest are said back)
    let people = if req.mentions.is_empty() { Vec::new() } else { people_of(&app, &t) };
    let mut mentioned: Vec<Person> = Vec::new();
    let mut not_shared: Vec<String> = Vec::new();
    for m in req.mentions.iter().take(MENTIONS_MAX) {
        let m = m.trim().trim_start_matches('@').to_lowercase();
        if m.is_empty() || m == user.username || mentioned.iter().any(|p| p.username == m) || not_shared.contains(&m) {
            continue;
        }
        match people.iter().find(|p| p.username == m) {
            Some(p) => mentioned.push(p.clone()),
            None => not_shared.push(m),
        }
    }
    let op = Op {
        id: format!("c{}", crypto::random_token(8)),
        kind: req.kind.clone(),
        by: user.username.clone(),
        name: name.clone(),
        at: now_ms(),
        text: req.text.trim().to_string(),
        anchor: if req.kind == "add" { req.anchor.clone() } else { None },
        target: if req.kind == "add" { None } else { req.target.clone() },
        mentions: mentioned.iter().map(|p| p.username.clone()).collect(),
        applied: None,
        key: None,
    };
    let taken_back = {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut q = load(&f);
        q.path = path.clone();
        // taking back one's own waiting comment (or answer): it never goes into the file
        let own = (req.kind == "delete")
            .then(|| q.ops.iter().position(|o| Some(&o.id) == req.target.as_ref() && o.applied.is_none() && o.by == user.username && matches!(o.kind.as_str(), "add" | "reply")))
            .flatten();
        // one an office is putting into the file right now: deleted there after it (an answer to it
        // that waits goes with it)
        let busy = own.is_some_and(|i| {
            let now = now_ms();
            CLAIMS.lock().unwrap_or_else(|e| e.into_inner()).get(&q.ops[i].id).is_some_and(|c| c.1 > now)
        });
        if let (Some(i), false) = (own, busy) {
            let gone = q.ops.remove(i).id;
            q.ops.retain(|o| !(o.applied.is_none() && o.target.as_deref() == Some(gone.as_str())));
            store(&f, &q)?;
            true
        } else if busy {
            q.ops.push(op.clone());
            store(&f, &q)?;
            false
        } else {
            if req.kind == "delete" && !t.write {
                return Err(AppError::forbidden());
            }
            if q.ops.len() >= OPS_MAX {
                return Err(AppError::new(axum::http::StatusCode::TOO_MANY_REQUESTS, "too many comments wait for this file: open it in the office to take them in"));
            }
            q.ops.push(op.clone());
            store(&f, &q)?;
            false
        }
    };
    crate::osada1::edits::commented(&st, &path, &json!({ "op": op.id, "kind": op.kind, "by": op.by, "target": op.target, "back": taken_back }));
    if !taken_back {
        tell_mentioned(&app, &user, &name, &t, &op, &mentioned);
    }
    Ok(Json(json!({ "op": if taken_back { Value::Null } else { json!(op) }, "mentioned": op.mentions, "not_shared": not_shared })))
}

/// The people a comment mentions hear it: at once in osada, and by mail from the one who wrote it
/// when they have a mailbox here (in the background: the comment does not wait for the mail).
fn tell_mentioned(app: &Arc<App>, user: &User, name: &str, t: &Target, op: &Op, people: &[Person]) {
    let file = t.path.name().unwrap_or("a file").to_string();
    let excerpt: String = op.text.chars().take(300).collect();
    for p in people {
        let url = format!("/view/{}{}", p.loc, if p.sub.is_empty() { String::new() } else { format!("/{}", url_path(&p.sub)) });
        crate::osada1::live::send_user(p.id, "mention", &json!({ "by": op.by, "name": name, "file": file, "url": url, "text": excerpt, "op": op.id }));
        crate::activity::record(1, "files", "comment_mention", &user.username, &p.username, json!(file), None);
        let Some(to) = crate::osada1::users::find_person(app, &p.username).and_then(|x| x.aliases.first().cloned()) else { continue };
        let site = app.cfg.public_url.clone().unwrap_or_default();
        let link = format!("{}{url}", site.trim_end_matches('/'));
        let l = crate::osada1::sendmail::Letter {
            to,
            subject: format!("{name} mentioned you in \u{201c}{file}\u{201d}"),
            text: format!("{name} mentioned you in a comment on \u{201c}{file}\u{201d}:\n\n{excerpt}\n\n{link}\n"),
            html: format!(
                "<p>{n} mentioned you in a comment on <b>{f}</b>:</p><blockquote>{x}</blockquote><p><a href=\"{l}\">{l}</a></p>",
                n = esc(name), f = esc(&file), x = esc(&excerpt).replace('\n', "<br>"), l = esc(&link)
            ),
        };
        let (app, user, name) = (app.clone(), user.clone(), name.to_string());
        tokio::spawn(async move {
            if let Err(e) = crate::osada1::sendmail::send_as(&app, &user, &name, &l).await {
                tracing::debug!("comments: no mail about the mention: {e}");
            }
        });
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[derive(Deserialize)]
struct ClaimReq {
    edit: String,
    loc: String,
    path: String,
}

/// The waiting comments for an office that edits the file: taken for a minute by it (another
/// editing of the same file gets none of them meanwhile), in the order they were made.
async fn claim(State(app): State<Arc<App>>, user: User, Json(req): Json<ClaimReq>) -> Res<Json<Value>> {
    let t = files::resolve(&app, &user, &req.loc, &req.path).await?;
    if !t.write {
        return Err(AppError::forbidden());
    }
    let (st, path) = (store_of(&t), t.path.to_string());
    if !crate::osada1::edits::editing(&req.edit, user.id, &st, &path) {
        return Err(AppError::conflict("not an editing of this file"));
    }
    let f = file_of(&app.cfg.data, &st, &path);
    let q = {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load(&f)
    };
    let now = now_ms();
    // waiting ones that answer one already in the file: its key there
    let keys: HashMap<String, String> = q.ops.iter().filter_map(|o| Some((o.id.clone(), o.key.clone()?))).collect();
    let mut claims = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
    claims.retain(|_, (_, until)| *until > now);
    let mut out = Vec::new();
    for mut o in q.ops.into_iter().filter(|o| o.applied.is_none()) {
        if let Some(k) = o.target.as_ref().and_then(|t| keys.get(t)) {
            o.target = Some(k.clone());
        }
        match claims.get(&o.id) {
            Some((e, _)) if *e != req.edit => continue,
            _ => {}
        }
        claims.insert(o.id.clone(), (req.edit.clone(), now + CLAIM_MS));
        out.push(o);
    }
    Ok(Json(json!({ "ops": out })))
}

/// A save of the file (files.rs) by an office that took comments in (`x-comments: <id>=<key>,...`,
/// the key of the comment in the file, if it made one): they are in the file at `etag`.
pub fn saved(app: &App, store_name: &str, path: &str, etag: &str, user: &User, headers: &HeaderMap) {
    let Some(list) = headers.get("x-comments").and_then(|v| v.to_str().ok()) else { return };
    let pairs: Vec<(&str, Option<&str>)> = list
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(OPS_MAX)
        .map(|x| match x.split_once('=') {
            Some((id, key)) => (id, Some(key).filter(|k| !k.is_empty() && k.len() <= 200)),
            None => (x, None),
        })
        .collect();
    applied(app, store_name, path, etag, user, &pairs);
}

#[derive(Deserialize)]
struct TakenReq {
    edit: String,
    loc: String,
    path: String,
    /// Which, and the key of what each made in the file.
    done: Vec<(String, Option<String>)>,
}

/// An editing in a room (rooms.rs), whose saves are anybody's in it, put what it claimed into the
/// document, and that is in the file now.
async fn taken(State(app): State<Arc<App>>, user: User, Json(req): Json<TakenReq>) -> Res<Json<Value>> {
    let t = files::resolve(&app, &user, &req.loc, &req.path).await?;
    let (st, path) = (store_of(&t), t.path.to_string());
    if !t.write || !crate::osada1::edits::editing(&req.edit, user.id, &st, &path) {
        return Err(AppError::forbidden());
    }
    let etag = t.backend.stat(&t.path).await?.etag();
    // only what this one took
    let mine: Vec<(&str, Option<&str>)> = {
        let claims = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
        let ok = |id: &str| claims.get(id).is_some_and(|c| c.0 == req.edit);
        req.done.iter().take(OPS_MAX).filter(|d| ok(&d.0)).map(|d| (d.0.as_str(), d.1.as_deref().filter(|k| !k.is_empty() && k.len() <= 200))).collect()
    };
    applied(&app, &st, &path, &etag, &user, &mine);
    Ok(Json(json!({ "n": mine.len() })))
}

fn applied(app: &App, store_name: &str, path: &str, etag: &str, user: &User, pairs: &[(&str, Option<&str>)]) {
    let ids: Vec<&str> = pairs.iter().map(|p| p.0).collect();
    if ids.is_empty() {
        return;
    }
    let f = file_of(&app.cfg.data, store_name, path);
    let n = {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut q = load(&f);
        let mut n = 0;
        for o in q.ops.iter_mut().filter(|o| o.applied.is_none() && ids.contains(&o.id.as_str())) {
            o.applied = Some(etag.to_string());
            o.key = pairs.iter().find(|p| p.0 == o.id).and_then(|p| p.1).map(String::from);
            n += 1;
        }
        if n > 0 && store(&f, &q).is_err() {
            return;
        }
        n
    };
    if n > 0 {
        let mut claims = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
        for id in &ids {
            claims.remove(*id);
        }
        drop(claims);
        tracing::debug!("comments: {n} taken into {path} by {}", user.username);
        crate::osada1::edits::commented(store_name, path, &json!({ "applied": ids, "etag": etag }));
    }
}

/// A view of the file with its comments was made (renditions.rs): the ones taken in are in it.
pub fn rendered(app: &App, store_name: &str, path: &str) {
    let f = file_of(&app.cfg.data, store_name, path);
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut q = load(&f);
    let before = q.ops.len();
    // waiting answers to them name them by their key in the file from now on
    let keys: HashMap<String, String> = q.ops.iter().filter(|o| o.applied.is_some()).filter_map(|o| Some((o.id.clone(), o.key.clone()?))).collect();
    for o in q.ops.iter_mut().filter(|o| o.applied.is_none()) {
        if let Some(k) = o.target.as_ref().and_then(|t| keys.get(t)) {
            o.target = Some(k.clone());
        }
    }
    q.ops.retain(|o| o.applied.is_none());
    if q.ops.len() != before {
        let _ = store(&f, &q);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(kind: &str, text: &str, anchor: Option<Value>, target: Option<&str>) -> AddReq {
        AddReq { kind: kind.into(), text: text.into(), anchor, target: target.map(String::from), mentions: vec![] }
    }

    #[test]
    fn what_a_comment_needs() {
        let at = Some(json!({ "page": 1, "quote": "the fox" }));
        assert!(check(&req("add", "a comment", at.clone(), None), false).is_ok());
        assert!(check(&req("add", "  ", at.clone(), None), true).is_err());
        assert!(check(&req("add", "nowhere", None, None), true).is_err());
        assert!(check(&req("add", "a list", Some(json!([1])), None), true).is_err());
        assert!(check(&req("add", &"x".repeat(TEXT_MAX + 1), at.clone(), None), true).is_err());
        assert!(check(&req("reply", "yes", None, Some("k1")), false).is_ok());
        assert!(check(&req("reply", "yes", None, None), false).is_err());
        // resolving is for those who may change the file
        assert!(check(&req("resolve", "", None, Some("k1")), false).is_err());
        assert!(check(&req("resolve", "", None, Some("k1")), true).is_ok());
        assert!(check(&req("edit", "x", None, Some("k1")), true).is_err());
        let big = Some(json!({ "quote": "x".repeat(ANCHOR_MAX) }));
        assert!(check(&req("add", "too far", big, None), true).is_err());
    }

    #[test]
    fn a_queue_on_disk() {
        let root = std::env::temp_dir().join(format!("osada-comments-{}", std::process::id()));
        let f = file_of(&root, "u1", "/a/b.docx");
        assert!(f.starts_with(root.join("comments").join("u1")));
        assert_ne!(f, file_of(&root, "u1", "/a/c.docx"));
        assert_ne!(f, file_of(&root, "g0123", "/a/b.docx"));
        assert!(load(&f).ops.is_empty());
        let op = Op { id: "c1".into(), kind: "add".into(), by: "alice".into(), name: "Alice A".into(), at: 1, text: "hi".into(), anchor: Some(json!({ "cell": "B2" })), target: None, mentions: vec![], applied: None, key: None };
        let q = Queue { path: "/a/b.docx".into(), ops: vec![op.clone()] };
        store(&f, &q).unwrap();
        assert_eq!(load(&f).ops, vec![op]);
        // nothing waiting: no file
        store(&f, &Queue::default()).unwrap();
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn paths_in_links() {
        assert_eq!(url_path("/a b/c#d.docx"), "a%20b/c%23d.docx");
        assert_eq!(url_path("/Zpráva.docx"), "Zpr%C3%A1va.docx");
    }
}
