//! osada's office in windows of its own (Round 62): WordCraft, GridCraft and DeckCraft as programs of
//! this computer, in the same live session as everyone who has the file open in a browser. No web
//! engine, no WebAssembly, no copy of the file to be uploaded: the app and osada talk about what
//! changes.
//!
//! The apps come with the package osada-craft, built with osada's crates inside (office/), under
//! `<OSADA_CRAFT_APPS, else /usr/libexec/osada-craft, /usr/local/libexec/osada-craft>/<PIN>/`. The
//! PIN is the server's (`/api/craft`): apps of another one than the server's browsers have are not
//! used, the browser's are.
//!
//! This program is the app's way to osada, as the page is in a browser (static1/craft.js). It starts
//! the app with a socket's name in OSADA_ROOM (office/host/src/native.rs: both ways the JSON's and
//! the bytes' lengths, the JSON, the bytes), makes the requests the app asks for with this
//! computer's password (rooms and files, nothing else), passes on what osada's live stream says of
//! the document, and keeps what osada does not have yet:
//! `~/.local/share/osada-desktop/craft/<id>/{kept.bin,meta.json}`.
use crate::config::{self, data_dir, write_private};
use crate::open::Req;
use crate::remote::Remote;
use crate::{apps, state};
use gtk::{gio, glib};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Msg = (Value, Vec<u8>);

/// By extension: the app and what it is called.
const APPS: &[(&str, &str, &str)] = &[("docx", "wordcraft", "WordCraft"), ("xlsx", "gridcraft", "GridCraft"), ("pptx", "deckcraft", "DeckCraft")];
/// What an app may ask osada for.
const MAY: &[&str] = &["/api/room/", "/api/raw/"];
const MAX: usize = 1 << 30;
/// Documents everything of which is in osada are kept here for opening them without a connection,
/// that long.
const KEPT_DAYS: u64 = 60;

/// What the app writes over the document (office/host/src/bar.rs).
fn texts() -> Value {
    json!({
        "error": "it did not open: {error}",
        "gone": "the file is gone from osada, or you may not open it any more",
        "opening": "opening…",
        "locked": "{who} has it open in a program or checked out: read only here until it is done",
        "offline": "no connection: it is kept on this computer, and goes to osada when there is one",
        "waiting": "no connection…",
        "readonly": "no connection: read only until there is one, as others have this file too",
        "looking": "read only",
        "lost": "osada desktop is gone: save this document on this computer to keep your changes",
        "other": "open elsewhere in another version of the editors: read only here; open it again",
    })
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/* ---- the apps on this computer ---- */

pub fn app_for(name: &str) -> Option<(&'static str, &'static str)> {
    let e = apps::ext_of(name);
    APPS.iter().find(|a| a.0 == e).map(|a| (a.1, a.2))
}

fn dirs() -> Vec<PathBuf> {
    match std::env::var_os("OSADA_CRAFT_APPS") {
        Some(d) => vec![d.into()],
        None => vec!["/usr/libexec/osada-craft".into(), "/usr/local/libexec/osada-craft".into()],
    }
}

/// The versions (PINs) of the apps here.
pub fn pins() -> Vec<String> {
    let mut v: Vec<String> = dirs()
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|r| r.flatten())
        .filter(|e| APPS.iter().any(|a| e.path().join(a.1).is_file()))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v.dedup();
    v
}

fn exe(app: &str, pin: &str) -> Option<PathBuf> {
    if pin.is_empty() || !pin.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    dirs().into_iter().map(|d| d.join(pin).join(app)).find(|p| p.is_file())
}

/// The app for the file, when there is one here that goes with the server's version. Err: why not,
/// when there would be one.
pub async fn native(name: &str) -> Result<Option<PathBuf>, String> {
    let Some((app, title)) = app_for(name) else { return Ok(None) };
    let have = pins();
    if have.is_empty() {
        return Ok(None);
    }
    let Some(r) = state::remote() else { return Ok(None) };
    let pin = match gio::spawn_blocking(move || r.craft()).await.map_err(|_| "failed".to_string())? {
        Ok(v) => {
            let p = v["pin"].as_str().unwrap_or("").to_string();
            if p != state::cfg().craft_pin {
                state::change(|c| c.craft_pin = p.clone());
            }
            p
        }
        // no connection: as it was the last time
        Err(e) if e.status == 0 => state::cfg().craft_pin,
        Err(_) => String::new(),
    };
    if pin.is_empty() {
        return Ok(None);
    }
    match exe(app, &pin) {
        Some(p) => Ok(Some(p)),
        None => Err(format!("{title} on this computer is of another version than osada's (here {}, there {pin}): update osada-craft. Opened in the browser.", have.join(", "))),
    }
}

/* ---- the documents ---- */

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct Meta {
    server: String,
    user: String,
    loc: String,
    path: String,
    name: String,
    /// osada does not have all of it
    pending: bool,
    at: i64,
}

#[derive(Default)]
struct Doc {
    meta: Meta,
    dir: PathBuf,
    /// a file is there of what was kept
    kept: bool,
    /// the app's start it is (0: not running): what comes from an earlier one is nothing any more
    run: u64,
    to: Option<Sender<Msg>>,
    begun: bool,
    /// "/api/edit"'s
    edit: Option<String>,
    view: bool,
    here: i64,
    said: Value,
    saved_at: i64,
    /// telling osada of it now; once more after that
    busy: bool,
    again: bool,
    comments_due: i64,
    taking: bool,
    commented: Option<async_channel::Sender<Value>>,
    exe: PathBuf,
}

/// One of them, for the windows and the tests.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub loc: String,
    pub path: String,
    pub app: String,
    pub running: bool,
    pub pending: bool,
    pub view: bool,
    pub state: String,
    pub said: Value,
}

enum Ev {
    From(String, u64, Value),
    Exit(String, u64, bool),
    Conn(Option<String>),
    /// the stream could not be had: the status
    Off(u16),
    Live(String, Value),
}

thread_local! {
    static DOCS: RefCell<BTreeMap<String, Doc>> = const { RefCell::new(BTreeMap::new()) };
    static EV: RefCell<Option<async_channel::Sender<Ev>>> = const { RefCell::new(None) };
    static CONN: RefCell<Option<String>> = const { RefCell::new(None) };
    /// tried, and there is none
    static OFF: Cell<Option<u16>> = const { Cell::new(None) };
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

/// The connection as it is now, for the threads.
static REMOTE: Mutex<Option<Remote>> = Mutex::new(None);
/// The live stream is wanted; its thread runs.
static LIVE: Mutex<(bool, bool)> = Mutex::new((false, false));

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<R>(id: &str, f: impl FnOnce(&mut Doc) -> R) -> Option<R> {
    DOCS.with(|d| d.borrow_mut().get_mut(id).map(f))
}

fn tell(id: &str, v: Value, b: Vec<u8>) {
    with(id, |d| {
        if let Some(t) = &d.to {
            let _ = t.send((v, b));
        }
    });
}

fn find(server: &str, user: &str, loc: &str, path: &str) -> Option<String> {
    let p = path.trim_matches('/');
    DOCS.with(|d| d.borrow().iter().find(|(_, x)| x.meta.server == server && x.meta.user == user && x.meta.loc == loc && x.meta.path.trim_matches('/') == p).map(|(k, _)| k.clone()))
}

fn running_ids() -> Vec<String> {
    DOCS.with(|d| d.borrow().iter().filter(|(_, x)| x.run != 0).map(|(k, _)| k.clone()).collect())
}

/// How many are open.
pub fn running() -> usize {
    running_ids().len()
}

fn waits(d: &Doc) -> bool {
    d.said["pending"] == true || d.said["unsaved"] == true
}

fn clock(ms: i64) -> String {
    let t = (ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r fills tm from t
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

fn describe(d: &Doc) -> String {
    let title = app_for(&d.meta.name).map_or("osada's office", |a| a.1);
    if d.run == 0 {
        return format!("changed in {title}, not saved to osada yet; kept on this computer since {}: open it when there is a connection", clock(d.meta.at));
    }
    let s = &d.said;
    let state = match s["phase"].as_str().unwrap_or("opening") {
        "opening" => "opening",
        "error" => "it did not open",
        "gone" => "the file is gone from osada",
        _ if !s["lock"].is_null() => "read only: someone has it locked",
        "offline" if s["unsaved"] == true || s["pending"] == true => "no connection: kept on this computer",
        "offline" => "no connection",
        _ if s["write"] != true => "read only",
        _ if s["unsaved"] == true => "saving",
        _ => "saved to osada",
    };
    format!("in {title}: {state}{}", if s["checkout"] == true { "; checked out by you" } else { "" })
}

/// What is open, and what is kept here that osada does not have.
pub fn snapshot() -> Vec<Item> {
    DOCS.with(|d| {
        d.borrow()
            .iter()
            .filter(|(_, x)| x.run != 0 || x.meta.pending)
            .map(|(k, x)| Item {
                id: k.clone(),
                name: x.meta.name.clone(),
                loc: x.meta.loc.clone(),
                path: x.meta.path.clone(),
                app: app_for(&x.meta.name).map_or("", |a| a.0).into(),
                running: x.run != 0,
                pending: if x.run != 0 { waits(x) } else { x.meta.pending },
                view: x.view,
                state: describe(x),
                said: x.said.clone(),
            })
            .collect()
    })
}

fn save_meta(d: &Doc) {
    let _ = write_private(&d.dir.join("meta.json"), &serde_json::to_vec(&d.meta).unwrap_or_default());
}

fn root() -> PathBuf {
    data_dir().join("craft")
}

/// After a start: what was kept here; what osada has all of goes after a while.
pub fn start() {
    let (tx, rx) = async_channel::unbounded::<Ev>();
    EV.with(|e| *e.borrow_mut() = Some(tx));
    let mut waiting = Vec::new();
    for e in std::fs::read_dir(root()).into_iter().flatten().flatten() {
        let dir = e.path();
        let meta: Meta = std::fs::read(dir.join("meta.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let kept = dir.join("kept.bin").is_file();
        let old = now() - meta.at > KEPT_DAYS as i64 * 86_400_000;
        if meta.name.is_empty() || !kept || (old && !meta.pending) {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        if meta.pending {
            waiting.push(meta.name.clone());
        }
        DOCS.with(|d| d.borrow_mut().insert(e.file_name().to_string_lossy().to_string(), Doc { meta, dir, kept, ..Default::default() }));
    }
    if !waiting.is_empty() {
        state::notify(&format!("Not saved to osada yet, kept on this computer: {}. Open files shows them.", waiting.join(", ")));
    }
    glib::spawn_future_local(async move {
        while let Ok(e) = rx.recv().await {
            heard(e);
        }
    });
    glib::timeout_add_local(Duration::from_secs(1), || {
        tick();
        glib::ControlFlow::Continue
    });
}

/// The settings changed (signed in as someone else, a new password).
pub fn signed_in() {
    if running() > 0 {
        *lock(&REMOTE) = state::remote();
    }
}

/* ---- opening ---- */

/// The file in its app, live. `exe`: `native`'s answer.
pub async fn open(r: &Req, exe: PathBuf) -> Result<(), String> {
    let c = state::cfg();
    let rem = state::remote().ok_or("not signed in")?;
    let path = format!("/{}", r.path.trim_matches('/'));
    if let Some(id) = find(&c.server, &c.user, &r.loc, &path) {
        if with(&id, |d| d.run != 0) == Some(true) {
            tell(&id, json!({ "t": "front" }), Vec::new());
            if !r.ro && with(&id, |d| std::mem::take(&mut d.view)) == Some(true) {
                // looked at until now: another editing, one that writes
                let old = with(&id, |d| d.edit.take()).flatten();
                online(id).await;
                close_edit(old);
            }
            return Ok(());
        }
    }
    *lock(&REMOTE) = Some(rem.clone());
    live_on();
    let t0 = Instant::now();
    while CONN.with(|c| c.borrow().is_none()) && OFF.with(|o| o.get().is_none()) && t0.elapsed() < Duration::from_secs(6) {
        glib::timeout_future(Duration::from_millis(40)).await;
    }
    let conn = CONN.with(|c| c.borrow().clone());
    let had = find(&c.server, &c.user, &r.loc, &path);
    let mut view = r.ro;
    let mut edit = None;
    if conn.is_some() {
        let (rr, l, p, ro) = (rem.clone(), r.loc.clone(), path.clone(), r.ro);
        let got = gio::spawn_blocking(move || -> crate::remote::Res<(bool, String)> {
            let w = rr.who(&l, &p)?;
            let view = ro || !w.write && w.lock.is_none();
            let e = rr.post("/api/edit/open", &json!({ "loc": l, "path": p, "view": view, "conn": conn }))?;
            Ok((view, e["id"].as_str().unwrap_or("").to_string()))
        })
        .await
        .map_err(|_| "failed".to_string())?;
        match got {
            Ok((v, e)) => (view, edit) = (v, Some(e)),
            Err(e) if e.status == 0 => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let kept = had.as_ref().is_some_and(|id| with(id, |d| d.kept) == Some(true));
    if edit.is_none() && !kept {
        live_maybe_off();
        return Err("there is no connection to osada, and the file was not opened on this computer before".into());
    }
    let id = had.unwrap_or_else(|| {
        let id = format!("{:x}{:04x}", now(), std::process::id() & 0xffff);
        DOCS.with(|d| d.borrow_mut().insert(id.clone(), Doc { dir: root().join(&id), ..Default::default() }));
        id
    });
    let run = RUNS.with(|r| {
        r.set(r.get() + 1);
        r.get()
    });
    let res = with(&id, |d| -> Result<(), String> {
        d.meta = Meta { server: c.server.clone(), user: c.user.clone(), loc: r.loc.clone(), path: path.clone(), name: r.name.clone(), pending: d.meta.pending, at: if d.meta.pending { d.meta.at } else { now() } };
        std::fs::create_dir_all(&d.dir).map_err(|e| e.to_string())?;
        save_meta(d);
        (d.view, d.edit, d.here, d.said, d.begun, d.exe) = (view, edit.clone(), now(), Value::Null, false, exe);
        (d.comments_due, d.taking, d.commented) = (now() + 1000, false, None);
        d.to = Some(launch(&id, run, d)?);
        d.run = run;
        Ok(())
    });
    if let Some(Err(e)) = res {
        close_edit(edit);
        forget_if_empty(&id);
        live_maybe_off();
        return Err(e);
    }
    eprintln!("osada desktop: {} in its app (run {run})", r.name);
    state::changed();
    Ok(())
}

/// Where the sockets are: this person's own.
fn sockets() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let d = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).map_or_else(root, |p| p.join("osada-desktop"));
    std::fs::create_dir_all(&d)?;
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
    Ok(d)
}

fn launch(id: &str, run: u64, d: &Doc) -> Result<Sender<Msg>, String> {
    let at = sockets().map_err(|e| e.to_string())?.join(format!("{id}.sock"));
    let _ = std::fs::remove_file(&at);
    let l = UnixListener::bind(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    l.set_nonblocking(true).map_err(|e| e.to_string())?;
    // the app's own settings here: a WordCraft of this computer's keeps its own
    let conf = config::config_dir().join("craft");
    let _ = std::fs::create_dir_all(&conf);
    let mut child = std::process::Command::new(&d.exe)
        .current_dir(&d.dir)
        .env("OSADA_ROOM", &at)
        .env("XDG_CONFIG_HOME", &conf)
        // (its windows' name and icon: the entries the package has for them)
        .env("OSADA_APP_ID", format!("{}.{}", state::APP_ID, d.exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{}: {e}", d.exe.display()))?;
    let (to, tos) = channel::<Msg>();
    let back = to.clone();
    let ev = EV.with(|e| e.borrow().clone()).ok_or("not started")?;
    let (id, kept) = (id.to_string(), d.dir.join("kept.bin"));
    std::thread::spawn(move || {
        let mut met = false;
        for _ in 0..4000 {
            match l.accept() {
                Ok((s, _)) => {
                    let _ = std::fs::remove_file(&at);
                    met = true;
                    // (until the app is gone, or drops the line)
                    talk(s, tos, back, &id, run, &ev, &kept);
                    break;
                }
                Err(_) => {
                    if !matches!(child.try_wait(), Ok(None)) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
        }
        let _ = std::fs::remove_file(&at);
        let _ = child.wait();
        let _ = ev.send_blocking(Ev::Exit(id, run, met));
    });
    Ok(to)
}

fn read_msg(r: &mut impl Read) -> std::io::Result<Msg> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h)?;
    let n = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as usize;
    if n(0) > MAX || n(4) > MAX {
        return Err(std::io::Error::other("too long"));
    }
    let (mut j, mut b) = (vec![0; n(0)], vec![0; n(4)]);
    r.read_exact(&mut j)?;
    r.read_exact(&mut b)?;
    Ok((serde_json::from_slice(&j)?, b))
}

fn write_msg(w: &mut impl Write, v: &Value, b: &[u8]) -> std::io::Result<()> {
    let j = v.to_string();
    let mut m = Vec::with_capacity(8 + j.len() + b.len());
    m.extend_from_slice(&(j.len() as u32).to_le_bytes());
    m.extend_from_slice(&(b.len() as u32).to_le_bytes());
    m.extend_from_slice(j.as_bytes());
    m.extend_from_slice(b);
    w.write_all(&m)
}

/// The line to an app, in a thread of its own: its requests and what it has kept are done here, the
/// window's thread hears the rest.
fn talk(s: UnixStream, tos: Receiver<Msg>, back: Sender<Msg>, id: &str, run: u64, ev: &async_channel::Sender<Ev>, kept: &std::path::Path) {
    let _ = s.set_nonblocking(false);
    let Ok(mut w) = s.try_clone() else { return };
    std::thread::spawn(move || {
        for (v, b) in tos {
            if write_msg(&mut w, &v, &b).is_err() {
                return;
            }
        }
    });
    let mut r = BufReader::new(s);
    while let Ok((mut v, b)) = read_msg(&mut r) {
        match v["t"].as_str().unwrap_or("") {
            "http" => {
                let back = back.clone();
                std::thread::spawn(move || request(v, b, back));
                continue;
            }
            "keep" => {
                let done = if v["none"] == true { std::fs::remove_file(kept).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) } else { write_private(kept, &b) };
                if let Err(e) = done {
                    eprintln!("osada desktop: {}: {e}", kept.display());
                    v["failed"] = json!(e.to_string());
                }
            }
            _ => {}
        }
        if ev.send_blocking(Ev::From(id.to_string(), run, v)).is_err() {
            return;
        }
    }
}

/// A request of an app's. Status 0: it got nowhere, or a copy answered instead of osada.
fn request(v: Value, body: Vec<u8>, back: Sender<Msg>) {
    let s = |k: &str| v[k].as_str().unwrap_or("");
    let path = s("path");
    let headers: Vec<(String, String)> =
        v["headers"].as_array().into_iter().flatten().filter_map(|h| Some((h.get(0)?.as_str()?.to_string(), h.get(1)?.as_str()?.to_string()))).filter(|h| !h.0.eq_ignore_ascii_case("authorization")).collect();
    let rem = lock(&REMOTE).clone();
    let (status, etag, got) = match rem {
        Some(r) if MAY.iter().any(|m| path.starts_with(m)) => r.raw(s("method"), path, &headers, &body),
        _ => (0, None, Vec::new()),
    };
    let _ = back.send((json!({ "t": "http", "id": v["id"], "status": status, "etag": etag }), got));
}

/* ---- osada's live stream: one for all documents here ---- */

fn live_on() {
    let mut l = lock(&LIVE);
    l.0 = true;
    if l.1 {
        return;
    }
    l.1 = true;
    OFF.with(|o| o.set(None));
    let Some(ev) = EV.with(|e| e.borrow().clone()) else { return };
    std::thread::spawn(move || live_thread(&ev));
}

/// Nothing is open: the stream ends with the next that comes down it.
fn live_maybe_off() {
    if running() == 0 {
        lock(&LIVE).0 = false;
    }
}

fn live_thread(ev: &async_channel::Sender<Ev>) {
    let mut wait = 1;
    loop {
        // (whether it goes on is decided with the lock held: `live_on` starts another one after)
        {
            let mut l = lock(&LIVE);
            if !l.0 {
                l.1 = false;
                break;
            }
        }
        let t0 = Instant::now();
        let rem = lock(&REMOTE).clone();
        match rem.map(|r| r.live()) {
            Some(Ok(s)) => listen(s, ev),
            Some(Err(e)) => {
                let _ = ev.send_blocking(Ev::Off(e.status));
            }
            None => {}
        }
        let _ = ev.send_blocking(Ev::Conn(None));
        if t0.elapsed() > Duration::from_secs(60) {
            wait = 1;
        }
        for _ in 0..wait * 5 {
            std::thread::sleep(Duration::from_millis(200));
            if !lock(&LIVE).0 {
                break;
            }
        }
        wait = (wait * 2).min(30);
    }
    let _ = ev.send_blocking(Ev::Conn(None));
}

fn listen(s: Box<dyn Read + Send + Sync>, ev: &async_channel::Sender<Ev>) {
    use std::io::BufRead;
    let mut r = BufReader::new(s);
    let (mut name, mut data, mut line) = (String::new(), String::new(), String::new());
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let l = line.trim_end_matches(['\r', '\n']);
        if let Some(v) = l.strip_prefix("event:") {
            name = v.trim().to_string();
        } else if let Some(v) = l.strip_prefix("data:") {
            data.push_str(v.trim());
        } else if l.is_empty() {
            if let (false, Ok(d)) = (data.is_empty(), serde_json::from_str::<Value>(&data)) {
                let e = if name == "hello" { Ev::Conn(d["conn"].as_str().map(str::to_string)) } else { Ev::Live(name.clone(), d) };
                if ev.send_blocking(e).is_err() {
                    return;
                }
            }
            name.clear();
            data.clear();
        } else if l.starts_with(':') && !lock(&LIVE).0 {
            return;
        }
    }
}

/* ---- what comes ---- */

fn heard(e: Ev) {
    match e {
        Ev::From(id, run, v) => {
            if with(&id, |d| d.run == run) == Some(true) {
                from_app(&id, v);
            }
        }
        Ev::Exit(id, run, met) => {
            if with(&id, |d| d.run == run) == Some(true) {
                if !met {
                    let name = with(&id, |d| d.meta.name.clone()).unwrap_or_default();
                    state::notify(&format!("{name}: its app did not start."));
                }
                over(&id);
            }
        }
        Ev::Conn(c) => {
            if CONN.with(|x| std::mem::replace(&mut *x.borrow_mut(), c.clone())) == c {
                return;
            }
            OFF.with(|o| o.set(if c.is_none() { Some(0) } else { None }));
            for id in running_ids() {
                if c.is_none() {
                    if with(&id, |d| d.begun) == Some(true) {
                        tell(&id, json!({ "t": "online", "edit": null }), Vec::new());
                    }
                } else {
                    glib::spawn_future_local(online(id));
                }
            }
        }
        Ev::Off(status) => {
            let first = OFF.with(|o| o.replace(Some(status))) != Some(status);
            if status == 401 && first {
                state::notify("osada no longer knows this computer's password: sign in again in the settings.");
            }
        }
        Ev::Live(name, data) => from_osada(&name, data),
    }
}

fn from_osada(name: &str, v: Value) {
    let Some(e) = v["edit"].as_str() else { return };
    let Some(id) = DOCS.with(|d| d.borrow().iter().find(|(_, x)| x.run != 0 && x.edit.as_deref() == Some(e)).map(|(k, _)| k.clone())) else { return };
    match name {
        "room" => {
            if let ("moved", Some(p)) = (v["kind"].as_str().unwrap_or(""), v["path"].as_str()) {
                let name = with(&id, |d| {
                    if let Some(l) = v["loc"].as_str() {
                        d.meta.loc = l.to_string();
                    }
                    d.meta.path = format!("/{}", p.trim_matches('/'));
                    if let Some(n) = p.trim_matches('/').rsplit('/').next().filter(|n| !n.is_empty()) {
                        d.meta.name = n.to_string();
                    }
                    save_meta(d);
                    d.meta.name.clone()
                });
                tell(&id, json!({ "t": "named", "name": name }), Vec::new());
                state::changed();
            }
            tell(&id, json!({ "t": "event", "e": v }), Vec::new());
        }
        // checked out, or open in a program: osada says what that is for this one when it comes in again
        "lock" => {
            glib::spawn_future_local(online(id));
        }
        "comments" if v["applied"].is_null() && v["back"].is_null() => {
            with(&id, |d| d.comments_due = 0);
        }
        _ => {}
    }
}

fn from_app(id: &str, v: Value) {
    match v["t"].as_str().unwrap_or("") {
        "ready" => begin(id),
        "say" => {
            let shown = with(id, |d| {
                let was = describe(d);
                let saved = d.said["unsaved"] == true && v["unsaved"] != true && v["phase"] == "live";
                d.said = v;
                if saved {
                    d.saved_at = now();
                }
                kept_state(d);
                describe(d) != was
            });
            if shown == Some(true) {
                state::changed();
            }
        }
        "keep" => {
            with(id, |d| {
                d.kept = v["none"] != true && v["failed"].is_null();
                kept_state(d);
            });
        }
        "commented" => {
            if let Some(t) = with(id, |d| d.commented.take()).flatten() {
                let _ = t.try_send(v["done"].clone());
            }
        }
        // the document; the app may have others, of this computer's
        "closed" => over(id),
        _ => {}
    }
}

/// Whether something is kept that osada has not: known after a crash, too.
fn kept_state(d: &mut Doc) {
    let p = waits(d);
    if p != d.meta.pending {
        d.meta.pending = p;
        d.meta.at = now();
        save_meta(d);
    }
}

/// The app is there: the document's start.
fn begin(id: &str) {
    let user = state::cfg().user;
    // SAFETY: getrandom writes at most 8 bytes into the buffer
    let mut seed = [0u8; 8];
    let got = unsafe { libc::getentropy(seed.as_mut_ptr().cast(), seed.len()) };
    let seed = if got == 0 { u64::from_le_bytes(seed) >> 1 } else { now() as u64 ^ (std::process::id() as u64) << 44 };
    let again = with(id, |d| {
        let kept = if d.kept { std::fs::read(d.dir.join("kept.bin")).unwrap_or_default() } else { Vec::new() };
        let (n, m) = (kept.len(), &d.meta);
        let v = json!({
            "t": "start", "loc": m.loc, "path": m.path, "name": m.name, "edit": d.edit, "shared": false, "seed": seed.to_string(),
            "kept": n, "file": 0, "etag": null, "bar": true, "texts": texts(), "author": user,
        });
        if let Some(t) = &d.to {
            let _ = t.send((v, kept));
        }
        d.begun = true;
        d.edit.is_none()
    });
    if again == Some(true) && CONN.with(|c| c.borrow().is_some()) {
        glib::spawn_future_local(online(id.to_string()));
    }
}

/// The stream is there (again), or the file's lock changed: the editing goes on with it, or a new
/// one; one after another.
async fn online(id: String) {
    if with(&id, |d| std::mem::replace(&mut d.busy, true)) != Some(false) {
        with(&id, |d| d.again = true);
        return;
    }
    loop {
        with(&id, |d| d.again = false);
        let Some((begun, run, edit, view, loc, path)) = with(&id, |d| (d.begun, d.run, d.edit.clone(), d.view, d.meta.loc.clone(), d.meta.path.clone())) else { return };
        let (conn, rem) = (CONN.with(|c| c.borrow().clone()), state::remote());
        if let (true, Some(conn), Some(r)) = (begun && run != 0, conn, rem) {
            let got = gio::spawn_blocking(move || -> crate::remote::Res<String> {
                if let Some(e) = edit {
                    if r.post("/api/edit/alive", &json!({ "id": e, "conn": conn }))?["known"] != false {
                        return Ok(e);
                    }
                }
                Ok(r.post("/api/edit/open", &json!({ "loc": loc, "path": path, "view": view, "conn": conn }))?["id"].as_str().unwrap_or("").to_string())
            })
            .await;
            match got {
                Ok(Ok(e)) => {
                    if with(&id, |d| d.run == run) != Some(true) {
                        // closed meanwhile
                        close_edit(Some(e));
                    } else {
                        with(&id, |d| (d.edit, d.here) = (Some(e.clone()), now()));
                        tell(&id, json!({ "t": "online", "edit": e }), Vec::new());
                    }
                }
                // it is not there any more, or not for this person
                Ok(Err(e)) if [403, 404].contains(&e.status) => tell(&id, json!({ "t": "event", "e": { "kind": "moved" } }), Vec::new()),
                Ok(Err(e)) => eprintln!("osada desktop: {e}"),
                Err(_) => {}
            }
        }
        if with(&id, |d| d.again) != Some(true) {
            break;
        }
    }
    with(&id, |d| d.busy = false);
}

fn close_edit(id: Option<String>) {
    let (Some(id), Some(r)) = (id.filter(|i| !i.is_empty()), state::remote()) else { return };
    std::thread::spawn(move || {
        let _ = r.post("/api/edit/close", &json!({ "id": id }));
    });
}

fn tick() {
    let ids = running_ids();
    if ids.is_empty() || CONN.with(|c| c.borrow().is_none()) {
        return;
    }
    for id in ids {
        let t = now();
        let Some((edit, due, comments)) = with(&id, |d| {
            let due = d.begun && d.edit.is_some() && t - d.here > 55_000;
            if due {
                d.here = t;
            }
            let c = !d.taking && t >= d.comments_due && !d.view && d.said["phase"] == "live" && d.said["write"] == true;
            if c {
                d.taking = true;
            }
            (d.edit.clone(), due, c)
        }) else {
            continue;
        };
        let (Some(edit), Some(r)) = (edit, state::remote()) else { continue };
        if due {
            let (id, e, r) = (id.clone(), edit.clone(), r.clone());
            glib::spawn_future_local(async move {
                let known = gio::spawn_blocking(move || r.post("/api/edit/alive", &json!({ "id": e }))).await;
                if matches!(known, Ok(Ok(v)) if v["known"] == false) {
                    online(id).await;
                }
            });
        }
        if comments {
            glib::spawn_future_local(async move {
                let next = match take_comments(&id, edit, r).await {
                    Ok(n) => n,
                    Err(e) => {
                        eprintln!("osada desktop: comments: {e}");
                        60_000
                    }
                };
                with(&id, |d| (d.taking, d.comments_due) = (false, if d.comments_due == 0 { 0 } else { now() + next }));
            });
        }
    }
}

/// Comments made on osada's page of the file while nobody had it open (comments.rs): the app puts
/// them into the document, and osada hears of it once the file has them. In how long to look again.
async fn take_comments(id: &str, edit: String, r: Remote) -> Result<i64, String> {
    let Some(at) = with(id, |d| {
        d.comments_due = 1;
        json!({ "edit": edit, "loc": d.meta.loc, "path": d.meta.path })
    }) else {
        return Ok(0);
    };
    let post = |r: Remote, p: &'static str, v: Value| async move { gio::spawn_blocking(move || r.post(p, &v)).await.map_err(|_| "failed".to_string())?.map_err(|e| e.to_string()) };
    let ops = post(r.clone(), "/api/comments/claim", at.clone()).await?["ops"].clone();
    if ops.as_array().is_none_or(|o| o.is_empty()) {
        return Ok(120_000);
    }
    let (tx, rx) = async_channel::bounded(1);
    with(id, |d| d.commented = Some(tx));
    tell(id, json!({ "t": "comments", "ops": ops }), Vec::new());
    let done = glib::future_with_timeout(Duration::from_secs(5), rx.recv()).await;
    let Ok(Ok(done)) = done else { return Ok(20_000) };
    glib::timeout_future(Duration::from_millis(400)).await;
    tell(id, json!({ "t": "save" }), Vec::new());
    for _ in 0..400 {
        match with(id, |d| (waits(d), d.edit.as_deref() == Some(&edit))) {
            Some((false, true)) => {
                let mut v = at;
                v["done"] = done;
                post(r, "/api/comments/taken", v).await?;
                return Ok(120_000);
            }
            Some((true, true)) => glib::timeout_future(Duration::from_millis(100)).await,
            _ => break,
        }
    }
    Ok(20_000)
}

/* ---- closing ---- */

/// A document is closed, or its app gone.
fn over(id: &str) {
    let Some((name, edit, lost)) = with(id, |d| {
        let lost = waits(d);
        (d.run, d.begun, d.to) = (0, false, None);
        d.meta.pending = lost && d.kept;
        d.meta.at = now();
        save_meta(d);
        (d.meta.name.clone(), d.edit.take(), lost.then_some(d.kept))
    }) else {
        return;
    };
    close_edit(edit);
    match lost {
        Some(true) => state::notify(&format!("{name}: osada does not have your last changes yet. They are kept on this computer: open it again when there is a connection.")),
        Some(false) => state::notify(&format!("{name}: closed before osada had your last changes.")),
        None => eprintln!("osada desktop: {name} closed"),
    }
    forget_if_empty(id);
    live_maybe_off();
    state::changed();
}

fn forget_if_empty(id: &str) {
    let gone = with(id, |d| d.run == 0 && !d.kept) == Some(true);
    if gone {
        if let Some(d) = DOCS.with(|d| d.borrow_mut().remove(id)) {
            let _ = std::fs::remove_dir_all(&d.dir);
        }
    }
}

/// The app's window, brought to the front.
pub fn front(id: &str) {
    tell(id, json!({ "t": "front" }), Vec::new());
}

/// Its window asked to close.
pub fn close(id: &str) {
    tell(id, json!({ "t": "close" }), Vec::new());
}

/// One that is kept here, opened again.
pub fn again(id: &str) {
    let Some(r) = with(id, |d| Req { loc: d.meta.loc.clone(), path: d.meta.path.clone(), name: d.meta.name.clone(), ro: false }) else { return };
    glib::spawn_future_local(async move {
        let name = r.name.clone();
        let e = match native(&name).await {
            Ok(Some(exe)) => open(&r, exe).await,
            Ok(None) => Err("its app is not on this computer any more".to_string()),
            Err(e) => Err(e.replace(" Opened in the browser.", "")),
        };
        if let Err(e) = e {
            state::notify(&format!("{name}: {e}"));
        }
    });
}

/// What is kept of it here goes: the person said so.
pub fn forget(id: &str) {
    with(id, |d| {
        if d.run == 0 {
            d.kept = false;
        }
    });
    forget_if_empty(id);
    state::changed();
}

/// osada desktop ends: every document's window closed, what it has saved. Whether all did.
pub async fn close_all() -> bool {
    for id in running_ids() {
        close(&id);
    }
    for _ in 0..300 {
        if running() == 0 {
            break;
        }
        glib::timeout_future(Duration::from_millis(100)).await;
    }
    running() == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_there_and_back() {
        let mut b = Vec::new();
        write_msg(&mut b, &json!({ "t": "ž" }), b"xyz").unwrap();
        let mut r = b.as_slice();
        assert_eq!(read_msg(&mut r).unwrap(), (json!({ "t": "ž" }), b"xyz".to_vec()));
        assert!(read_msg(&mut r).is_err());
    }

    #[test]
    fn the_apps_by_name() {
        assert_eq!(app_for("A report.DOCX"), Some(("wordcraft", "WordCraft")));
        assert_eq!(app_for("x.pptx").map(|a| a.0), Some("deckcraft"));
        assert_eq!(app_for("x.odt"), None);
        assert_eq!(app_for(".xlsx"), None);
    }
}
