//! A document open in the Craft editors (Round 62): everyone who has it open is in one room and
//! works on the same document at once, in the browser and in the desktop programs alike.
//!
//! osada understands nothing of it. A room is a numbered list of updates (what the editors' sync
//! core, office/sync, makes: Loro updates) that osada keeps and passes on: `push` takes one, gives
//! it the next number and sends it to the others down their event streams (live.rs). Who missed one
//! (its number is not the next) asks for the list from there (`log`). That is a write and a send
//! for each, whatever the size of the document: the merging is the editors' work.
//!
//! A member of a room is an editing (edits.rs), which already has the person, the file, the event
//! stream and its end. The first member reads the file, makes the document of it and gives that
//! (`seed`); the others get the same file (`base`) and the list. One member at a time, the `saver`,
//! writes the document to the file: an ordinary save (`PUT /api/raw`, If-Match) with `x-room` and
//! `x-room-seq` (what of the list it has), which the room hears of (`saved`).
//!
//! The list is on disk (data/rooms/<id>/) before anyone else hears of an update, so nothing is lost
//! when a browser or osada dies before the file was written: a room with something not in the file
//! stays until somebody opens the file again. One whose everything is in the file goes with its
//! last member: the file is the document.
//!
//! The file changed by somebody else (an upload, WebDAV, the sync): the room's saver takes that in
//! (`outside`), the sync core merges it with what the room did since its last save.
//!
//! An editor that was without a connection comes back into its room and sends what it did meanwhile,
//! or, when that room is over, puts it on top of the file in the next one. To know then what of its
//! own work the file has already, it numbers its pushes, and osada remembers the last number of each
//! document (its `key`) in a room that ended with everything saved (`closed`).

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

use crate::osada1::{
    auth::User,
    crypto, edits,
    error::{AppError, Res},
    files::{self, resolve, store_of},
    App,
};

/// The biggest file that opens in a room (the editors read it whole).
const BASE_MAX: u64 = 100 << 20;
/// One update, or a snapshot, at most.
const PUSH_MAX: usize = 64 << 20;
/// A picture at most, and all of a room's.
const BLOB_MAX: usize = 64 << 20;
const BLOBS_MAX: u64 = 512 << 20;
/// An update this small goes with its event; a bigger one is asked for.
const INLINE: usize = 48 << 10;
/// Who shall make the document of the file has this long; then another member may.
const SEED_MS: u64 = 45_000;
/// The list gets a new beginning (a snapshot) when it has this many updates or bytes since the last.
const COMPACT_N: u64 = 400;
const COMPACT_BYTES: u64 = 4 << 20;
/// Whether a member may still write the file is looked up this often.
const RECHECK_MS: u64 = 30_000;
/// A room with something unsaved that nobody opened again for this long goes.
const KEEP_MS: u64 = 90 * 24 * 3_600_000;
const MEMBERS: usize = 100;
/// Rooms a person is in at once.
const ROOMS_EACH: usize = 60;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Clone, Serialize, Deserialize)]
struct Meta {
    id: String,
    store: String,
    path: String,
    /// `word`, `sheet`, `slides`
    app: String,
    /// The document's shape in the updates (the sync core's number): a client with another is not
    /// let in while the room is.
    shape: u32,
    /// The file's version the document was made of (the `base` kept here).
    base: String,
    /// The version the room last wrote, or began with.
    etag: String,
    /// The list's last number that is in that version.
    saved: u64,
    /// The numbers up to here are the snapshot.
    snap: u64,
    next_slot: u32,
    /// Somebody made the document.
    live: bool,
    touched: u64,
    /// The updates that are what somebody else wrote into the file since `saved`: with them the list
    /// up to `saved` is what the file is.
    #[serde(default)]
    taken: Vec<u64>,
    /// The number of the last push of each slot, of those in the snapshot.
    #[serde(default)]
    pushes: BTreeMap<u32, u32>,
    /// Whose slot is whose: the documents' own keys, over their connections.
    #[serde(default)]
    keys: BTreeMap<u32, String>,
    /// The key of the document that is the list's beginning.
    #[serde(default)]
    by: String,
    /// Somebody's own, who may only read the file and is in no room with one who writes (Round 66):
    /// the document it is made of is theirs, nobody else is shown it.
    #[serde(default)]
    reader: Option<i64>,
}

struct Member {
    slot: u32,
    user_id: i64,
    user: String,
    write: bool,
    checked: u64,
    loc: String,
    path: String,
    /// Where its person is in the document, as the editor put it.
    at: Option<Value>,
}

struct Entry {
    slot: u32,
    /// Its member's own number for it (0: none).
    push: u32,
    off: u64,
    len: u32,
}

struct Room {
    m: Meta,
    dir: PathBuf,
    members: BTreeMap<String, Member>,
    /// After the snapshot: number m.snap + 1 and on.
    log: Vec<Entry>,
    file: fs::File,
    end: u64,
    seeding: Option<(String, u64)>,
    /// The file is a version the room did not write.
    outside: Option<String>,
    blobs: u64,
    /// Goes up with each state told: a member sees which of two is the newer one.
    told: u64,
}

/// A room that ended with everything in the file: who had sent what.
#[derive(Clone, Serialize, Deserialize)]
struct Closed {
    at: u64,
    pushes: BTreeMap<String, u32>,
}
/// Of these many rooms, for as long as an unsaved one is kept.
const CLOSED_MAX: usize = 2000;
static CLOSED: LazyLock<Mutex<(PathBuf, HashMap<String, Closed>)>> = LazyLock::new(Mutex::default);

/// `r` is over.
fn close(r: &Room) {
    if r.m.live && r.saved_all() {
        let mut g = CLOSED.lock().unwrap_or_else(|e| e.into_inner());
        g.1.insert(r.m.id.clone(), Closed { at: now_ms(), pushes: r.pushes() });
        g.1.retain(|_, c| now_ms().saturating_sub(c.at) < KEEP_MS);
        if g.1.len() > CLOSED_MAX {
            let mut at: Vec<u64> = g.1.values().map(|c| c.at).collect();
            at.sort_unstable();
            let from = at[at.len() - CLOSED_MAX];
            g.1.retain(|_, c| c.at >= from);
        }
        if let (Some(d), Ok(b)) = (g.0.parent(), serde_json::to_vec(&g.1)) {
            let t = d.join("closed.new");
            if let Err(e) = fs::write(&t, b).and_then(|()| fs::rename(&t, &g.0)) {
                tracing::error!("rooms: {e}");
            }
        }
    }
    let _ = fs::remove_dir_all(&r.dir);
}

static ROOMS: LazyLock<Mutex<HashMap<String, Room>>> = LazyLock::new(Mutex::default);

fn rooms() -> std::sync::MutexGuard<'static, HashMap<String, Room>> {
    ROOMS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/room/join", post(join))
        .route("/api/room/{id}/base", get(base))
        .route("/api/room/{id}/seed", post(seed))
        .route("/api/room/{id}/log", get(log))
        .route("/api/room/{id}/push", post(push))
        .route("/api/room/{id}/snapshot", post(snapshot))
        .route("/api/room/{id}/at", post(at))
        .route("/api/room/{id}/blob/{hash}", get(blob_get).put(blob_put))
        .layer(DefaultBodyLimit::max(PUSH_MAX))
}

fn io(e: std::io::Error) -> AppError {
    tracing::error!("rooms: {e}");
    AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "the room could not be kept")
}

impl Room {
    fn seq(&self) -> u64 {
        self.m.snap + self.log.len() as u64
    }
    fn write_meta(&self) -> std::io::Result<()> {
        let t = self.dir.join("meta.new");
        fs::write(&t, serde_json::to_vec(&self.m)?)?;
        fs::rename(t, self.dir.join("meta.json"))
    }
    fn log_name(&self) -> PathBuf {
        self.dir.join(format!("log.{}", self.m.snap))
    }
    /// Who writes the file: the first of those who may.
    fn saver(&self) -> Option<u32> {
        self.members.values().filter(|m| m.write).map(|m| m.slot).min()
    }
    /// The last push of each document (its key).
    fn pushes(&self) -> BTreeMap<String, u32> {
        let mut p = BTreeMap::new();
        for (slot, n) in self.m.pushes.iter().map(|(s, n)| (*s, *n)).chain(self.log.iter().map(|e| (e.slot, e.push))) {
            if let Some(k) = self.m.keys.get(&slot).filter(|_| n > 0) {
                let last = p.entry(k.clone()).or_insert(0);
                *last = n.max(*last);
            }
        }
        p
    }
    fn append(&mut self, slot: u32, push: u32, data: &[u8]) -> std::io::Result<u64> {
        // one write, so what a crash leaves is whole or cut off at the end (read_log)
        let mut b = Vec::with_capacity(data.len() + HEAD as usize);
        b.extend_from_slice(&slot.to_le_bytes());
        b.extend_from_slice(&push.to_le_bytes());
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(data);
        self.file.seek(SeekFrom::Start(self.end))?;
        self.file.write_all(&b)?;
        self.log.push(Entry { slot, push, off: self.end + HEAD, len: data.len() as u32 });
        self.end += b.len() as u64;
        self.m.touched = now_ms();
        Ok(self.seq())
    }
    fn state(&self) -> Value {
        let members: Vec<Value> = self.members.values().map(|m| json!({ "slot": m.slot, "user": m.user, "uid": m.user_id, "write": m.write, "at": m.at })).collect();
        json!({
            "n": self.told, "taken": self.m.taken, "live": self.m.live, "seq": self.seq(), "saved": self.m.saved, "etag": self.m.etag, "saver": self.saver(), "outside": self.outside,
            "compact": self.log.len() as u64 > COMPACT_N || self.end > COMPACT_BYTES, "members": members,
        })
    }
    /// `kind` to every member but `but`.
    fn tell(&self, but: Option<&str>, kind: &str, what: Value) {
        for k in self.members.keys().filter(|k| Some(k.as_str()) != but) {
            let mut d = what.clone();
            d["kind"] = json!(kind);
            d["room"] = json!(self.m.id);
            edits::tell(k, "room", d);
        }
    }
    fn tell_state(&mut self) {
        self.told += 1;
        self.tell(None, "state", self.state());
    }
    fn saved_all(&self) -> bool {
        !self.m.live || self.m.saved >= self.seq()
    }
}

/// A room of another version's editors is waited for this long: theirs come back after a restart.
const OTHER_MS: u64 = 120_000;

/// Before each update in a log file: its slot, its member's number, its length.
const HEAD: u64 = 12;

/// The updates in a log file: where each is, and where the last whole one ends.
fn read_log(f: &mut fs::File) -> std::io::Result<(Vec<Entry>, u64)> {
    let size = f.metadata()?.len();
    let mut out = Vec::new();
    let mut p = 0;
    f.seek(SeekFrom::Start(0))?;
    let mut r = std::io::BufReader::new(f);
    let mut h = [0u8; HEAD as usize];
    while p + HEAD <= size {
        r.read_exact(&mut h)?;
        let slot = u32::from_le_bytes([h[0], h[1], h[2], h[3]]);
        let push = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
        let len = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
        if p + HEAD + u64::from(len) > size {
            break;
        }
        out.push(Entry { slot, push, off: p + HEAD, len });
        r.seek_relative(i64::from(len))?;
        p += HEAD + u64::from(len);
    }
    Ok((out, p))
}

/// The rooms kept over a restart: those with something that is not in their file yet, and those
/// whose members come back in a moment.
pub fn start(app: &App) {
    let root = app.cfg.data.join("rooms");
    let _ = fs::create_dir_all(&root);
    let name = app.cfg.data.join("rooms-closed.json");
    let was = fs::read(&name).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    *CLOSED.lock().unwrap_or_else(|e| e.into_inner()) = (name, was);
    let Ok(dirs) = fs::read_dir(&root) else { return };
    for d in dirs.flatten().map(|d| d.path()) {
        let read = || -> std::io::Result<Room> {
            let m: Meta = serde_json::from_slice(&fs::read(d.join("meta.json"))?)?;
            let mut file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(d.join(format!("log.{}", m.snap)))?;
            let (log, end) = read_log(&mut file)?;
            file.set_len(end)?;
            let blobs = fs::read_dir(d.join("blobs")).map(|r| r.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
            Ok(Room { m, dir: d.clone(), members: BTreeMap::new(), log, file, end, seeding: None, outside: None, blobs, told: 0 })
        };
        match read() {
            Ok(r) if r.m.live && r.m.reader.is_none() && now_ms().saturating_sub(r.m.touched) < KEEP_MS => {
                rooms().insert(r.m.id.clone(), r);
            }
            _ => {
                let _ = fs::remove_dir_all(&d);
            }
        }
    }
    let n = rooms().len();
    if n > 0 {
        tracing::info!("rooms: {n} kept from before");
    }
    tokio::spawn(async {
        let mut t = tokio::time::interval(Duration::from_secs(60));
        t.tick().await;
        loop {
            t.tick().await;
            sweep();
        }
    });
}

/// Rooms nobody is in and whose everything is in the file, and those nobody came back to, go.
fn sweep() {
    let now = now_ms();
    let mut m = rooms();
    let gone: Vec<String> = m
        .iter()
        // a minute, for the members of a room that come back after a restart
        .filter(|(_, r)| r.members.is_empty() && now.saturating_sub(r.m.touched) > if r.saved_all() { 60_000 } else { KEEP_MS })
        .map(|(k, _)| k.clone())
        .collect();
    for k in gone {
        if let Some(r) = m.remove(&k) {
            close(&r);
        }
    }
}

#[derive(Deserialize)]
struct JoinReq {
    loc: String,
    path: String,
    /// The editing (edits.rs) that comes in.
    edit: String,
    app: String,
    shape: u32,
    /// The room it was in, when it comes back.
    #[serde(default)]
    room: Option<String>,
    /// Its document's own name, the same whenever that comes back.
    #[serde(default)]
    key: String,
}

/// An editing comes into its file's room; the first makes it. Asked again while the room has no
/// document yet, it says when to make it (`seed`).
async fn join(State(app): State<Arc<App>>, user: User, Json(req): Json<JoinReq>) -> Res<Json<Value>> {
    let t = resolve(&app, &user, &req.loc, &req.path).await?;
    let (store, path) = (store_of(&t), t.path.to_string());
    if !edits::of_file(&req.edit, user.id, &store, &path) {
        return Err(AppError::not_found());
    }
    let shared = shared(&app, &t)?;
    // somebody has it open in a program, or checked out: nobody else works on it meanwhile
    let lock = crate::osada1::locks::blocking(&store, &path, false).into_iter().next();
    let checkout = lock.as_ref().filter(|l| l.user_id == user.id && l.checkout).map(|l| l.until_ms / 1000);
    if let Some(l) = lock.filter(|_| checkout.is_none()) {
        return Ok(Json(json!({ "lock": l.json(user.id), "shared": shared })));
    }
    // one at a time makes a file's room
    let _one = files::one_writer(format!("room\u{1}{store}\u{1}{path}")).await;
    // what is made of the file goes to everybody who has it open: only who may write it makes it.
    // One who may only read it comes into the room when a writer made it or is making it, else has
    // one alone (Round 66: a reader could show the others, and through them save, what they liked)
    let writes = t.write && edits::writes(&req.edit);
    let (have, reader) = {
        let mut g = rooms();
        if g.values().filter(|r| r.members.values().any(|m| m.user_id == user.id)).count() >= ROOMS_EACH {
            return Err(AppError::new(StatusCode::TOO_MANY_REQUESTS, "too many files open: close some"));
        }
        let main = g.values().find(|r| r.m.store == store && r.m.path == path && r.m.reader.is_none());
        let there = main.filter(|r| writes || r.m.live || r.members.values().any(|m| m.write)).map(|r| r.m.id.clone());
        let (have, reader) = if writes || there.is_some() {
            again(&mut g, &store, &path);
            (there, None)
        } else {
            (g.values().find(|r| r.m.store == store && r.m.path == path && r.m.reader == Some(user.id)).map(|r| r.m.id.clone()), Some(user.id))
        };
        // (it is in one at a time)
        for r in g.values_mut().filter(|r| r.m.store == store && r.m.path == path && Some(&r.m.id) != have.as_ref()) {
            r.members.remove(&req.edit);
        }
        (have, reader)
    };
    let id = match have {
        Some(id) => id,
        None => {
            let (e, mut r) = t.backend.open(&t.path).await?;
            if e.is_dir {
                return Err(AppError::bad("no file"));
            }
            if e.size > BASE_MAX {
                return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too big to edit here"));
            }
            let mut b = Vec::with_capacity(e.size as usize);
            r.read_to_end(&mut b).await.map_err(io)?;
            let id = crypto::random_token(16);
            let dir = app.cfg.data.join("rooms").join(&id);
            let m = Meta {
                id: id.clone(), store: store.clone(), path: path.clone(), app: req.app.clone(), shape: req.shape, base: e.etag(), etag: e.etag(), saved: 0, snap: 0,
                next_slot: 1, live: false, touched: now_ms(), taken: Vec::new(), pushes: BTreeMap::new(), keys: BTreeMap::new(), by: String::new(), reader,
            };
            let room = tokio::task::spawn_blocking(move || -> std::io::Result<Room> {
                fs::create_dir_all(dir.join("blobs"))?;
                fs::write(dir.join("base"), &b)?;
                let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(dir.join("log.0"))?;
                let r = Room { m, dir, members: BTreeMap::new(), log: Vec::new(), file, end: 0, seeding: None, outside: None, blobs: 0, told: 0 };
                r.write_meta()?;
                Ok(r)
            })
            .await
            .map_err(|_| AppError::bad("the room was not made"))?
            .map_err(io)?;
            let mut g = rooms();
            if reader.is_none() {
                // (who read it meanwhile comes in too)
                again(&mut g, &store, &path);
            }
            g.insert(id.clone(), room);
            id
        }
    };
    let now_etag = t.backend.stat(&t.path).await.ok().map(|e| e.etag());
    let mut m = rooms();
    let Some(r) = m.get_mut(&id) else { return Err(AppError::conflict("again")) };
    if r.m.app != req.app || r.m.shape != req.shape {
        // another version of the editors made it (osada was updated) and nobody is in: a new room, of
        // the file. What only the old one has is with who did it too (their browser's copy), and
        // stays on disk a while
        let idle = now_ms().saturating_sub(r.m.touched) > OTHER_MS;
        if r.members.is_empty() && (r.saved_all() || idle) {
            if r.saved_all() {
                if let Some(r) = m.remove(&id) {
                    close(&r);
                }
            } else {
                tracing::warn!("rooms: {} was left with changes that are not in {}, by editors of another version", r.m.id, r.m.path);
                r.m.path = String::new();
                let _ = r.write_meta();
            }
            return Err(AppError::conflict("again"));
        }
        // another version of the editors has it open: this one looks on (or reloads)
        return Ok(Json(json!({ "other": { "app": r.m.app, "shape": r.m.shape }, "shared": shared })));
    }
    if r.members.is_empty() && r.m.live && r.saved_all() && now_etag.as_ref().is_some_and(|e| *e != r.m.etag) {
        // an empty room of an older file: nothing in it is needed
        if let Some(r) = m.remove(&id) {
            close(&r);
        }
        return Err(AppError::conflict("again"));
    }
    if r.members.len() >= MEMBERS && !r.members.contains_key(&req.edit) {
        return Err(AppError::new(StatusCode::TOO_MANY_REQUESTS, "too many have it open"));
    }
    let write = writes && r.m.reader.is_none();
    let new = !r.members.contains_key(&req.edit);
    if new {
        let slot = r.m.next_slot;
        r.m.next_slot += 1;
        if !req.key.is_empty() && req.key.len() <= 64 {
            r.m.keys.insert(slot, req.key.clone());
        }
        r.write_meta().map_err(io)?;
        r.members.insert(req.edit.clone(), Member { slot, user_id: user.id, user: user.username.clone(), write, checked: now_ms(), loc: req.loc.clone(), path: req.path.clone(), at: None });
    }
    // the file is not what the room last wrote (somebody wrote it while nobody was in)
    if r.m.live && now_etag.is_some() && now_etag.as_deref() != Some(r.m.etag.as_str()) {
        r.outside = now_etag;
    }
    let mut seed = false;
    if !r.m.live && (write || r.m.reader.is_some()) {
        let taken = r.seeding.as_ref().is_some_and(|(e, t)| *e != req.edit && now_ms() < *t && r.members.contains_key(e));
        if !taken {
            r.seeding = Some((req.edit.clone(), now_ms() + SEED_MS));
            seed = true;
        }
    }
    if new && r.m.live {
        r.tell_state();
    }
    let slot = r.members.get(&req.edit).map_or(0, |x| x.slot);
    let mut out = r.state();
    out["room"] = json!(id);
    out["slot"] = json!(slot);
    out["snap"] = json!(r.m.snap);
    out["base"] = json!(r.m.base);
    out["seed"] = json!(seed);
    out["write"] = json!(write);
    out["shared"] = json!(shared);
    out["user"] = json!(user.username);
    out["checkout"] = json!(checkout);
    // the beginning is the asker's (whose request's answer may have got lost)
    out["mine"] = json!(!req.key.is_empty() && r.m.by == req.key);
    out["old"] = json!(req.room.as_ref().and_then(|o| CLOSED.lock().unwrap_or_else(|e| e.into_inner()).1.get(o).map(|c| json!({ "push": c.pushes.get(&req.key).copied().unwrap_or(0) }))));
    Ok(Json(out))
}

/// Whether anybody else gets at the file too: a group's, somebody else's, one shared with a person,
/// a group, everyone, another osada or by a link.
fn shared(app: &App, t: &files::Target) -> Res<bool> {
    if t.group.is_some() || !t.root.is_root() {
        return Ok(true);
    }
    crate::osada1::shares::anyone(app, t)
}

#[derive(Deserialize)]
struct Who {
    /// The member (its editing's id).
    m: String,
}

/// The member `m` of room `id`, which has to be this person's; its right to write looked up again
/// now and then (a share taken back ends it).
async fn member(app: &App, user: &User, id: &str, m: &str, write: bool) -> Res<()> {
    let again = {
        let g = rooms();
        let r = g.get(id).ok_or_else(AppError::not_found)?;
        let x = r.members.get(m).filter(|x| x.user_id == user.id).ok_or_else(AppError::not_found)?;
        if write && !x.write {
            return Err(AppError::forbidden());
        }
        (now_ms().saturating_sub(x.checked) > RECHECK_MS).then(|| (x.loc.clone(), x.path.clone(), r.m.store.clone(), r.m.path.clone()))
    };
    if let Some((loc, path, store, real)) = again {
        let t = resolve(app, user, &loc, &path).await;
        let mut g = rooms();
        let r = g.get_mut(id).ok_or_else(AppError::not_found)?;
        let may = match t {
            Ok(t) if store_of(&t) == store && t.path.to_string() == real => Some(t.write),
            _ => None,
        };
        let Some(may) = may else {
            r.members.remove(m);
            r.tell_state();
            return Err(AppError::forbidden());
        };
        let turned = r.members.get_mut(m).is_some_and(|x| {
            x.checked = now_ms();
            let was = x.write;
            x.write &= may;
            was != x.write
        });
        if turned {
            r.tell_state();
        }
        if write && !may {
            return Err(AppError::forbidden());
        }
    }
    Ok(())
}

fn bytes(b: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/octet-stream"), (header::CACHE_CONTROL, "no-store")], b).into_response()
}

/// The file the document was made of.
async fn base(State(app): State<Arc<App>>, user: User, Path(id): Path<String>, Query(q): Query<Who>) -> Res<Response> {
    member(&app, &user, &id, &q.m, false).await?;
    let p = rooms().get(&id).map(|r| r.dir.join("base")).ok_or_else(AppError::not_found)?;
    Ok(bytes(tokio::fs::read(p).await.map_err(io)?))
}

/// The document, made of the file by the member asked to.
async fn seed(State(app): State<Arc<App>>, user: User, Path(id): Path<String>, Query(q): Query<Who>, body: Bytes) -> Res<Json<Value>> {
    let own = rooms().get(&id).is_some_and(|r| r.m.reader == Some(user.id));
    member(&app, &user, &id, &q.m, !own).await?;
    let mut g = rooms();
    let r = g.get_mut(&id).ok_or_else(AppError::not_found)?;
    if r.m.live || r.seeding.as_ref().is_none_or(|s| s.0 != q.m) {
        return Err(AppError::conflict("somebody else made it"));
    }
    let slot = r.members.get(&q.m).map_or(0, |x| x.slot);
    r.append(slot, 0, &body).map_err(io)?;
    r.m.live = true;
    r.m.by = r.m.keys.get(&slot).cloned().unwrap_or_default();
    // the document is the file's
    r.m.saved = r.seq();
    r.seeding = None;
    r.write_meta().map_err(io)?;
    r.tell_state();
    Ok(Json(json!({ "seq": r.seq(), "n": r.told })))
}

#[derive(Deserialize)]
struct LogQ {
    m: String,
    /// The last number it has.
    #[serde(default)]
    after: u64,
}

/// What came after number `after`: each its number (8 bytes), its slot (4), its length (4) and
/// itself; with the snapshot first when the list no longer goes back that far. All little endian.
async fn log(State(app): State<Arc<App>>, user: User, Path(id): Path<String>, Query(q): Query<LogQ>) -> Res<Response> {
    member(&app, &user, &id, &q.m, false).await?;
    let mut g = rooms();
    let r = g.get_mut(&id).ok_or_else(AppError::not_found)?;
    let mut out = Vec::new();
    let mut put = |seq: u64, slot: u32, b: &[u8]| {
        out.extend_from_slice(&seq.to_le_bytes());
        out.extend_from_slice(&slot.to_le_bytes());
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(b);
    };
    if q.after < r.m.snap {
        put(r.m.snap, 0, &fs::read(r.dir.join(format!("snap.{}", r.m.snap))).map_err(io)?);
    }
    let from = q.after.saturating_sub(r.m.snap) as usize;
    let at: Vec<(u64, u32, u64, u32)> = r.log.iter().enumerate().skip(from).map(|(i, e)| (r.m.snap + 1 + i as u64, e.slot, e.off, e.len)).collect();
    for (seq, slot, off, len) in at {
        let mut b = vec![0; len as usize];
        r.file.seek(SeekFrom::Start(off)).map_err(io)?;
        r.file.read_exact(&mut b).map_err(io)?;
        put(seq, slot, &b);
    }
    Ok(bytes(out))
}

#[derive(Deserialize)]
struct PushQ {
    m: String,
    /// Its number among the member's own.
    #[serde(default)]
    n: u32,
    /// The file's version that this is the taking in of.
    #[serde(default)]
    merged: Option<String>,
}

/// An update of the document: it gets the next number and goes to the others. With `merged` it is
/// what somebody else changed in the file, as the saver took it in: that and the room's knowing of
/// it are one step, so nobody takes the same in twice. (Nothing may have changed: an empty one.)
async fn push(State(app): State<Arc<App>>, user: User, Path(id): Path<String>, Query(q): Query<PushQ>, body: Bytes) -> Res<Json<Value>> {
    member(&app, &user, &id, &q.m, true).await?;
    if body.is_empty() && q.merged.is_none() {
        return Err(AppError::bad("nothing"));
    }
    let mut g = rooms();
    let r = g.get_mut(&id).ok_or_else(AppError::not_found)?;
    if !r.m.live {
        return Err(AppError::conflict("no document yet"));
    }
    let store = r.m.store.clone();
    let path = r.m.path.clone();
    if let Some(l) = crate::osada1::locks::blocking(&store, &path, false).into_iter().find(|l| l.user_id != user.id || !l.checkout) {
        return Err(crate::osada1::locks::locked_error(&l));
    }
    if q.merged.is_some() && r.outside != q.merged {
        return Err(AppError::conflict("taken in already"));
    }
    let first = r.saved_all();
    let slot = r.members.get(&q.m).map_or(0, |x| x.slot);
    let seq = if body.is_empty() { r.seq() } else { r.append(slot, q.n, &body).map_err(io)? };
    if let Some(etag) = q.merged {
        r.m.etag = etag;
        r.outside = None;
        if !body.is_empty() {
            r.m.taken.push(seq);
        }
        r.write_meta().map_err(io)?;
        if !body.is_empty() {
            r.tell(Some(&q.m), "up", up(seq, slot, &body));
        }
        r.tell_state();
        return Ok(Json(json!({ "seq": seq, "n": r.told })));
    }
    if first {
        r.write_meta().map_err(io)?;
    }
    r.tell(Some(&q.m), "up", up(seq, slot, &body));
    Ok(Json(json!({ "seq": seq })))
}

/// The news of an update, with it when it is small.
fn up(seq: u64, slot: u32, body: &[u8]) -> Value {
    let mut e = json!({ "seq": seq, "slot": slot });
    if body.len() <= INLINE {
        e["b"] = json!(base64::engine::general_purpose::STANDARD.encode(body));
    }
    e
}

#[derive(Deserialize)]
struct SnapQ {
    m: String,
    /// The number up to which it has everything.
    seq: u64,
}

/// The document as of a number: the list begins there from now on.
async fn snapshot(State(app): State<Arc<App>>, user: User, Path(id): Path<String>, Query(q): Query<SnapQ>, body: Bytes) -> Res<Json<Value>> {
    member(&app, &user, &id, &q.m, true).await?;
    let mut g = rooms();
    let r = g.get_mut(&id).ok_or_else(AppError::not_found)?;
    if !r.m.live || q.seq <= r.m.snap || q.seq > r.seq() || body.is_empty() {
        return Ok(Json(json!({ "ok": false })));
    }
    let old = (r.m.snap, r.log_name(), r.m.pushes.clone());
    let mut rest = Vec::new();
    for i in (q.seq - r.m.snap) as usize..r.log.len() {
        let e = &r.log[i];
        let mut b = vec![0; e.len as usize];
        r.file.seek(SeekFrom::Start(e.off)).map_err(io)?;
        r.file.read_exact(&mut b).map_err(io)?;
        rest.push((e.slot, e.push, b));
    }
    for e in r.log.iter().take((q.seq - r.m.snap) as usize).filter(|e| e.push > 0) {
        r.m.pushes.insert(e.slot, e.push);
    }
    fs::write(r.dir.join(format!("snap.{}", q.seq)), &body).map_err(io)?;
    let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(r.dir.join(format!("log.{}", q.seq))).map_err(io)?;
    // written aside whole, then the meta says it is the one
    let was = (std::mem::replace(&mut r.file, file), std::mem::take(&mut r.log), std::mem::replace(&mut r.end, 0));
    let r2: std::io::Result<()> = (|| {
        for (slot, push, b) in &rest {
            r.append(*slot, *push, b)?;
        }
        r.m.snap = q.seq;
        r.write_meta()
    })();
    if let Err(e) = r2 {
        (r.file, r.log, r.end) = was;
        (r.m.snap, r.m.pushes) = (old.0, old.2);
        return Err(io(e));
    }
    let _ = fs::remove_file(&old.1);
    let _ = fs::remove_file(r.dir.join(format!("snap.{}", old.0)));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AtReq {
    m: String,
    at: Value,
}

/// Where a member is in the document: to the others, kept for who comes.
async fn at(State(app): State<Arc<App>>, user: User, Path(id): Path<String>, Json(q): Json<AtReq>) -> Res<Json<Value>> {
    member(&app, &user, &id, &q.m, false).await?;
    if q.at.to_string().len() > 4096 {
        return Err(AppError::bad("too much of a place"));
    }
    let mut g = rooms();
    let r = g.get_mut(&id).ok_or_else(AppError::not_found)?;
    let Some(x) = r.members.get_mut(&q.m) else { return Err(AppError::not_found()) };
    x.at = Some(q.at.clone());
    let (slot, who) = (x.slot, x.user.clone());
    r.tell(Some(&q.m), "at", json!({ "slot": slot, "user": who, "at": q.at }));
    Ok(Json(json!({})))
}

fn hash_ok(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

async fn blob_get(State(app): State<Arc<App>>, user: User, Path((id, h)): Path<(String, String)>, Query(q): Query<Who>) -> Res<Response> {
    member(&app, &user, &id, &q.m, false).await?;
    if !hash_ok(&h) {
        return Err(AppError::bad("no such name"));
    }
    let p = rooms().get(&id).map(|r| r.dir.join("blobs").join(&h)).ok_or_else(AppError::not_found)?;
    Ok(bytes(tokio::fs::read(p).await.map_err(|_| AppError::not_found())?))
}

/// A picture somebody put in, by its SHA-256.
async fn blob_put(State(app): State<Arc<App>>, user: User, Path((id, h)): Path<(String, String)>, Query(q): Query<Who>, body: Bytes) -> Res<Json<Value>> {
    member(&app, &user, &id, &q.m, true).await?;
    if !hash_ok(&h) || hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&body)) != h {
        return Err(AppError::bad("not what its name says"));
    }
    if body.len() > BLOB_MAX {
        return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too big a picture"));
    }
    let mut g = rooms();
    let r = g.get_mut(&id).ok_or_else(AppError::not_found)?;
    let p = r.dir.join("blobs").join(&h);
    if !p.exists() {
        if r.blobs + body.len() as u64 > BLOBS_MAX {
            return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too many pictures at once: save and open it again"));
        }
        let t = r.dir.join("blobs").join(format!("{h}.new"));
        fs::write(&t, &body).and_then(|()| fs::rename(&t, &p)).map_err(io)?;
        r.blobs += body.len() as u64;
    }
    r.tell(Some(&q.m), "blob", json!({ "hash": h }));
    Ok(Json(json!({})))
}

/// The readers' own rooms of a file end; who is in one joins again.
fn again(g: &mut HashMap<String, Room>, store: &str, path: &str) {
    let ids: Vec<String> = g.values().filter(|r| r.m.reader.is_some() && r.m.store == store && r.m.path == path).map(|r| r.m.id.clone()).collect();
    for id in ids {
        let Some(r) = g.remove(&id) else { continue };
        for k in r.members.keys() {
            edits::tell(k, "room", json!({ "kind": "again", "room": id }));
        }
        close(&r);
    }
}

/// The file was written (files.rs, dav.rs and all others): by its room (its headers say so), or by
/// something else, which the room's saver takes in.
pub fn written(store: &str, path: &str, etag: &str, headers: Option<&HeaderMap>) {
    let mut g = rooms();
    // (who only reads it reads it again)
    again(&mut g, store, path);
    let Some(r) = g.values_mut().find(|r| r.m.store == store && r.m.path == path) else { return };
    let get = |k: &str| headers.and_then(|h| h.get(k)).and_then(|v| v.to_str().ok());
    let ours = get("x-room") == Some(r.m.id.as_str()) && get("x-edit-id").is_some_and(|e| r.members.contains_key(e));
    if ours {
        r.m.etag = etag.into();
        r.m.saved = get("x-room-seq").and_then(|s| s.parse().ok()).unwrap_or(0).clamp(r.m.saved, r.seq());
        r.outside = None;
        r.m.taken.clear();
        let _ = r.write_meta();
    } else if r.m.etag != etag {
        if !r.m.live {
            // not made yet: whoever makes it makes it of the file as it is now
            for k in r.members.keys().cloned().collect::<Vec<_>>() {
                edits::tell(&k, "room", json!({ "kind": "again", "room": r.m.id }));
            }
            let id = r.m.id.clone();
            if let Some(r) = g.remove(&id) {
                close(&r);
            }
            return;
        }
        r.outside = Some(etag.into());
    }
    r.tell_state();
}

/// The file was renamed, moved or deleted (`to` none), or a folder it is in: its room goes along, or
/// its members hear that there is no file any more.
pub fn moved(store: &str, from: &str, to: Option<(&str, &str)>) {
    let mut g = rooms();
    let prefix = format!("{}/", from.trim_end_matches('/'));
    for r in g.values_mut().filter(|r| r.m.store == store && (r.m.path == from || r.m.path.starts_with(&prefix))) {
        match to {
            Some((s, p)) => {
                let path = format!("{p}{}", &r.m.path[from.trim_end_matches('/').len()..]);
                for (k, m) in r.members.iter_mut() {
                    // where its person sees it now, when that is under the same root
                    let there = (*s == *store).then(|| seen(&r.m.path, &m.path, &path)).flatten();
                    let mut e = json!({ "kind": "moved", "room": r.m.id });
                    if let Some(p) = there {
                        m.path.clone_from(&p);
                        edits::goes(k, &path);
                        (e["loc"], e["path"]) = (json!(m.loc), json!(p));
                    }
                    edits::tell(k, "room", e);
                }
                r.m.store = s.into();
                r.m.path = path;
            }
            None => r.tell(None, "gone", json!({})),
        }
        let _ = r.write_meta();
    }
}

/// A file at `real` in its store that somebody has as `path` (their root may be a folder in it): as
/// what they have the one that is at `now`.
fn seen(real: &str, path: &str, now: &str) -> Option<String> {
    let (real, path, now) = (real.trim_matches('/'), path.trim_matches('/'), now.trim_matches('/'));
    let root = real.strip_suffix(path)?;
    if !root.is_empty() && !root.ends_with('/') {
        return None;
    }
    now.strip_prefix(root).map(Into::into)
}

/// An editing ended (edits.rs): it leaves its room.
pub fn left(edit: &str) {
    let mut g = rooms();
    let Some(r) = g.values_mut().find(|r| r.members.contains_key(edit)) else { return };
    r.members.remove(edit);
    if r.seeding.as_ref().is_some_and(|s| s.0 == edit) {
        r.seeding = None;
    }
    r.m.touched = now_ms();
    if r.members.is_empty() && !(r.m.live && !r.saved_all()) {
        let id = r.m.id.clone();
        if let Some(r) = g.remove(&id) {
            close(&r);
        }
        return;
    }
    let _ = r.write_meta();
    r.tell_state();
}

/// Whether the file has a room with something in it that is not in the file yet, and since when
/// (the pages say so instead of showing an old file as the whole truth).
pub fn members(store: &str, path: &str) -> Vec<i64> {
    rooms().values().filter(|r| r.m.live && r.m.store == store && r.m.path == path).flat_map(|r| r.members.values().map(|m| m.user_id)).collect()
}

pub fn unsaved(store: &str, path: &str) -> bool {
    rooms().values().any(|r| r.m.store == store && r.m.path == path && !r.saved_all())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(dir: &std::path::Path) -> Room {
        fs::create_dir_all(dir.join("blobs")).unwrap();
        let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(dir.join("log.0")).unwrap();
        let m = Meta { id: "r".into(), store: "u1".into(), path: "/a.docx".into(), app: "word".into(), shape: 1, base: "b".into(), etag: "b".into(), saved: 0, snap: 0, next_slot: 1, live: true, touched: now_ms(), taken: Vec::new(), pushes: BTreeMap::new(), keys: BTreeMap::from([(1, "k".into()), (3, "k".into())]), by: "k".into(), reader: None };
        Room { m, dir: dir.into(), members: BTreeMap::new(), log: Vec::new(), file, end: 0, seeding: None, outside: None, blobs: 0, told: 0 }
    }

    #[test]
    fn a_list_is_numbered_and_read_again() {
        let d = std::env::temp_dir().join(format!("osada-room-{}", std::process::id()));
        let mut r = room(&d);
        assert_eq!(r.append(1, 7, b"one").unwrap(), 1);
        assert_eq!(r.append(2, 0, b"two, longer").unwrap(), 2);
        assert!(!r.saved_all());
        // a crash in the middle of a write: what was whole is there
        r.file.write_all(&[9, 0, 0, 0, 1, 0, 0, 0, 200, 0, 0, 0, 1, 2]).unwrap();
        let mut f = fs::File::open(d.join("log.0")).unwrap();
        let (log, end) = read_log(&mut f).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!((log[0].push, log[1].slot, log[1].len, end), (7, 2, 11, r.end));
        assert_eq!(r.pushes(), BTreeMap::from([("k".into(), 7)]));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn the_saver_is_the_first_who_may_write() {
        let d = std::env::temp_dir().join(format!("osada-room2-{}", std::process::id()));
        let mut r = room(&d);
        let who = |slot, write| Member { slot, user_id: 1, user: "u".into(), write, checked: 0, loc: "home".into(), path: "a.docx".into(), at: None };
        assert_eq!(r.saver(), None);
        r.members.insert("z".into(), who(3, true));
        r.members.insert("a".into(), who(4, true));
        r.members.insert("b".into(), who(2, false));
        assert_eq!(r.saver(), Some(3));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_moved_file_as_each_sees_it() {
        assert_eq!(seen("/a/b.docx", "a/b.docx", "/c/b.docx").as_deref(), Some("c/b.docx"));
        // shared: the folder /s is this one's root
        assert_eq!(seen("/s/x/b.docx", "x/b.docx", "/s/b.docx").as_deref(), Some("b.docx"));
        assert_eq!(seen("/s/x/b.docx", "x/b.docx", "/other/b.docx"), None);
        assert_eq!(seen("/sx/b.docx", "b.docx", "/sx/c.docx").as_deref(), Some("c.docx"));
    }

    #[test]
    fn names_of_pictures() {
        assert!(hash_ok(&"a1".repeat(32)));
        assert!(!hash_ok("../../etc/passwd") && !hash_ok(&"A1".repeat(32)));
    }
}
