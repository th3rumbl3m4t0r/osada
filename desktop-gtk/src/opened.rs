//! osada's files open in programs on this computer.
//!
//! A file opened to edit is locked on osada (WebDAV LOCK, refreshed every few minutes), put into a
//! folder of its own here (~/.local/share/osada-desktop/open/<id>/<its name>) and given to the
//! program. Each save the program makes there goes up at once (PUT with the lock's token and the
//! version it was made from). When the program is done with it, the last save goes up, the lock
//! ends and the copy here goes (kept a week in …/closed/, just in case).
//!
//! When is a program done? What is seen of it: LibreOffice's lock file next to it (.~lock.<name>#),
//! a process of this person with the file open or named on its command line. Seen once, then gone
//! for two looks: done. A program never seen with it (one that reads the file and lets go) cannot
//! be told: the file stays in the list until "done" is pressed there.
//!
//! A save that cannot go up as the file (the lock was lost to someone else, or the file changed on
//! osada meanwhile) goes up next to it as "<name> (<user>'s copy …)", so nothing is lost; with the
//! network gone, it is kept and tried again. Read-only copies are only cleaned up.
use crate::config::{data_dir, write_private};
use crate::remote::{self, Remote};
use crate::{apps, state};
use gtk::prelude::*;
use gtk::{gio, glib};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const LOCK_SECS: u64 = 600;
const REFRESH_MS: i64 = 4 * 60_000;
const SEEN_WAIT_MS: i64 = 90_000;
const GONE_LOOKS: u32 = 2;
const KEEP_DAYS: u64 = 7;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub server: String,
    pub user: String,
    pub loc: String,
    pub path: String,
    pub name: String,
    pub href: String,
    /// "edit" | "read"
    pub mode: String,
    pub how: String,
    pub app_id: String,
    pub app_name: String,
    pub token: String,
    pub etag: String,
    pub sha: String,
    pub local: PathBuf,
    pub mtime: i128,
    pub size: u64,
    pub opened: i64,
    pub lock_at: i64,
    pub seen: bool,
    pub unknown: bool,
    pub lost: bool,
    pub pending: bool,
    pub saved_at: i64,
    pub error: String,
    pub copy_href: String,
    pub copy_name: String,
    #[serde(skip)]
    busy: bool,
    #[serde(skip)]
    gone: u32,
}

thread_local! {
    static LIST: RefCell<BTreeMap<String, Item>> = const { RefCell::new(BTreeMap::new()) };
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

pub fn id_of(server: &str, loc: &str, path: &str) -> String {
    sha(format!("{server}\n{loc}\n{path}").as_bytes())[..16].to_string()
}

fn state_file() -> PathBuf {
    crate::config::config_dir().join("open.json")
}

fn mtime_of(p: &Path) -> Option<(i128, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos() as i128;
    Some((t, m.len()))
}

pub fn snapshot() -> Vec<Item> {
    LIST.with(|l| l.borrow().values().cloned().collect())
}

pub fn count() -> usize {
    LIST.with(|l| l.borrow().len())
}

pub fn find(server: &str, loc: &str, path: &str) -> Option<Item> {
    let id = id_of(server, loc, path);
    LIST.with(|l| l.borrow().get(&id).cloned())
}

fn get(id: &str) -> Option<Item> {
    LIST.with(|l| l.borrow().get(id).cloned())
}

fn put(it: Item) {
    LIST.with(|l| l.borrow_mut().insert(it.id.clone(), it));
}

fn update(id: &str, f: impl FnOnce(&mut Item)) {
    LIST.with(|l| {
        if let Some(it) = l.borrow_mut().get_mut(id) {
            f(it);
        }
    });
}

fn persist() {
    let v = snapshot();
    let _ = write_private(&state_file(), &serde_json::to_vec_pretty(&v).unwrap_or_default());
}

fn changed() {
    persist();
    state::changed();
}

pub struct Begin {
    pub loc: String,
    pub path: String,
    pub name: String,
    pub href: String,
    pub mode: String,
    pub how: String,
    pub app_id: String,
    pub app_name: String,
    pub token: String,
    pub etag: String,
    pub bytes: Vec<u8>,
}

pub fn begin(b: Begin) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let c = state::cfg();
    let id = id_of(&c.server, &b.loc, &b.path);
    let dir = data_dir().join(if b.mode == "read" { "read-only" } else { "open" }).join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    let local = dir.join(&b.name);
    let _ = std::fs::set_permissions(&local, std::fs::Permissions::from_mode(0o600));
    std::fs::write(&local, &b.bytes).map_err(|e| e.to_string())?;
    std::fs::set_permissions(&local, std::fs::Permissions::from_mode(if b.mode == "read" { 0o444 } else { 0o644 })).map_err(|e| e.to_string())?;
    let (mtime, size) = mtime_of(&local).unwrap_or((0, 0));
    let it = Item {
        id: id.clone(),
        server: c.server.clone(),
        user: c.user.clone(),
        loc: b.loc,
        path: b.path,
        name: b.name,
        href: b.href,
        mode: b.mode,
        how: b.how,
        app_id: b.app_id,
        app_name: b.app_name,
        token: b.token,
        etag: b.etag,
        sha: sha(&b.bytes),
        local,
        mtime,
        size,
        opened: now(),
        lock_at: now(),
        ..Default::default()
    };
    put(it.clone());
    launch(&it);
    changed();
    Ok(id)
}

fn launch(it: &Item) {
    let r = if it.how == "program" && !it.app_id.is_empty() {
        apps::launch(&it.app_id, &it.local).or_else(|e| {
            state::notify(&format!("{e}: opened as the system does"));
            apps::launch_default(&it.local)
        })
    } else {
        apps::launch_default(&it.local)
    };
    if let Err(e) = r {
        state::notify(&format!("{}: {e}", it.name));
    }
}

/* ---- saves going up ---- */

fn stamp() -> String {
    let t = now() / 1000;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let tt = t as libc::time_t;
    // SAFETY: localtime_r fills tm from tt
    unsafe { libc::localtime_r(&tt, &mut tm) };
    format!("{}-{:02}-{:02} {:02}.{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

enum Up {
    Saved(String),
    Copy(String, String, String),
    Pending(String),
}

/// blocking: the bytes up, as the file or (lost) as a copy next to it
fn upload_blocking(r: &Remote, it: &Item, bytes: &[u8]) -> Up {
    let res: Result<Up, remote::Err> = (|| {
        if !it.copy_href.is_empty() {
            let (st, _) = r.put(&it.copy_href, bytes, "", "", false)?;
            if !(200..300).contains(&st) {
                return Err(remote::Err { status: st, msg: String::new() });
            }
            return Ok(Up::Saved(it.etag.clone()));
        }
        let (st, etag) = r.put(&it.href, bytes, &it.token, &it.etag, false)?;
        if st == 412 || st == 423 {
            let why = if st == 412 { "it changed in osada meanwhile" } else { "someone else has it now" };
            let (stem, ext) = match it.name.rfind('.') {
                Some(i) if i > 0 => (&it.name[..i], &it.name[i..]),
                _ => (it.name.as_str(), ""),
            };
            let dir = it.path.trim_matches('/').rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
            for k in 1..20 {
                let name = format!("{stem} ({}'s copy, {}{}){ext}", it.user, stamp(), if k > 1 { format!(" {k}") } else { String::new() });
                let h = remote::href(&it.loc, &if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") });
                let (st, _) = r.put(&h, bytes, "", "", true)?;
                if st == 412 {
                    continue;
                }
                if !(200..300).contains(&st) {
                    return Err(remote::Err { status: st, msg: String::new() });
                }
                return Ok(Up::Copy(h, name, why.to_string()));
            }
            return Err(remote::Err { status: 0, msg: "no free name for a copy".into() });
        }
        if !(200..300).contains(&st) {
            return Err(remote::Err { status: st, msg: String::new() });
        }
        Ok(Up::Saved(if etag.is_empty() { it.etag.clone() } else { etag }))
    })();
    match res {
        Ok(u) => u,
        Err(e) if e.status == 0 => Up::Pending(format!("not saved to osada yet ({e}); trying again")),
        Err(e) => Up::Pending(e.to_string()),
    }
}

/// a save the program made, up (async; one at a time per file)
async fn check(id: String) {
    let Some(it) = get(&id) else { return };
    if it.mode != "edit" || it.busy {
        return;
    }
    let Some((mtime, size)) = mtime_of(&it.local) else { return };
    if !it.pending && mtime == it.mtime && size == it.size {
        return;
    }
    let Ok(bytes) = std::fs::read(&it.local) else { return };
    let h = sha(&bytes);
    update(&id, |x| {
        x.mtime = mtime;
        x.size = size;
    });
    if h == it.sha && !it.pending {
        return;
    }
    let Some(r) = state::remote() else { return };
    update(&id, |x| x.busy = true);
    let it2 = it.clone();
    let up = gio::spawn_blocking(move || upload_blocking(&r, &it2, &bytes)).await.unwrap_or(Up::Pending("not saved".into()));
    update(&id, |x| {
        x.busy = false;
        match up {
            Up::Saved(etag) => {
                x.etag = etag;
                x.sha = h;
                x.saved_at = now();
                x.pending = false;
                x.error.clear();
            }
            Up::Copy(href, name, why) => {
                state::notify(&format!("{}: {why}. Your changes are saved next to it as {name}.", x.name));
                x.copy_href = href;
                x.copy_name = name;
                x.lost = true;
                x.sha = h;
                x.saved_at = now();
                x.pending = false;
                x.error.clear();
            }
            Up::Pending(e) => {
                x.pending = true;
                x.error = e;
            }
        }
    });
    changed();
}

async fn keep_lock(id: String) {
    let Some(it) = get(&id) else { return };
    if it.mode != "edit" || it.lost || it.token.is_empty() || now() - it.lock_at < REFRESH_MS {
        return;
    }
    let Some(r) = state::remote() else { return };
    update(&id, |x| x.lock_at = now());
    let it2 = it.clone();
    let res = gio::spawn_blocking(move || -> remote::Res<Option<Option<String>>> {
        if r.refresh(&it2.href, &it2.token, LOCK_SECS)? {
            return Ok(None);
        }
        Ok(Some(r.lock(&it2.href, &it2.app_name, LOCK_SECS)?))
    })
    .await;
    if let Ok(Ok(Some(l))) = res {
        match l {
            Some(t) => update(&id, |x| x.token = t),
            None => {
                update(&id, |x| {
                    x.lost = true;
                    x.token.clear();
                });
                state::notify(&format!("{}: osada lost this computer's lock and someone else has the file now; your saves go next to it as a copy.", it.name));
            }
        }
        changed();
    }
}

/* ---- when the program is done ---- */

fn lock_file(it: &Item) -> PathBuf {
    it.local.parent().unwrap_or(Path::new("/")).join(format!(".~lock.{}#", it.name))
}

fn decode(a: &str) -> String {
    let a = a.strip_prefix("file://").unwrap_or(a);
    percent_encoding::percent_decode_str(a).decode_utf8_lossy().to_string()
}

/// the files a process of this person has open or names on its command line
fn scan(paths: &HashSet<PathBuf>) -> HashSet<PathBuf> {
    let mut found = HashSet::new();
    if paths.is_empty() {
        return found;
    }
    let me = std::process::id().to_string();
    if Path::new("/proc/self/fd").exists() {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: getuid has no preconditions
        let uid = unsafe { libc::getuid() };
        let Ok(rd) = std::fs::read_dir("/proc") else { return found };
        for e in rd.flatten() {
            let pid = e.file_name().to_string_lossy().to_string();
            if !pid.chars().all(|c| c.is_ascii_digit()) || pid == me {
                continue;
            }
            let base = e.path();
            if base.metadata().map(|m| m.uid() != uid).unwrap_or(true) {
                continue;
            }
            if let Ok(cl) = std::fs::read(base.join("cmdline")) {
                for a in cl.split(|&b| b == 0) {
                    let p = PathBuf::from(decode(&String::from_utf8_lossy(a)));
                    if paths.contains(&p) {
                        found.insert(p);
                    }
                }
            }
            if let Ok(fds) = std::fs::read_dir(base.join("fd")) {
                for fd in fds.flatten() {
                    if let Ok(t) = std::fs::read_link(fd.path()) {
                        if paths.contains(&t) {
                            found.insert(t);
                        }
                    }
                }
            }
        }
    } else {
        // FreeBSD (no /proc): procstat's open files and ps's command lines
        let mut text = String::new();
        // SAFETY: getuid has no preconditions
        let uid = unsafe { libc::getuid() }.to_string();
        if let Ok(o) = std::process::Command::new("procstat").args(["-a", "-f"]).stderr(std::process::Stdio::null()).output() {
            text.push_str(&String::from_utf8_lossy(&o.stdout));
        }
        if let Ok(o) = std::process::Command::new("ps").args(["-U", &uid, "-o", "args="]).output() {
            text.push_str(&String::from_utf8_lossy(&o.stdout));
        }
        for p in paths {
            let s = p.display().to_string();
            if text.contains(&s) || text.contains(&format!("file://{}", remote::enc_path(&s).replace("%2F", "/"))) {
                found.insert(p.clone());
            }
        }
    }
    found
}

async fn tick() {
    let items = snapshot();
    if items.is_empty() {
        return;
    }
    let paths: HashSet<PathBuf> = items.iter().map(|i| i.local.clone()).collect();
    let busy = gio::spawn_blocking(move || scan(&paths)).await.unwrap_or_default();
    for it in items {
        keep_lock(it.id.clone()).await;
        if it.mode == "edit" {
            check(it.id.clone()).await;
        }
        let Some(it) = get(&it.id) else { continue };
        let used = busy.contains(&it.local) || lock_file(&it).exists();
        if used {
            if !it.seen || it.unknown {
                update(&it.id, |x| {
                    x.seen = true;
                    x.unknown = false;
                });
                changed();
            }
            update(&it.id, |x| x.gone = 0);
        } else if it.seen {
            update(&it.id, |x| x.gone += 1);
            if it.gone + 1 >= GONE_LOOKS {
                finish(it.id.clone(), "closed").await;
            }
        } else if !it.unknown && now() - it.opened > SEEN_WAIT_MS {
            update(&it.id, |x| x.unknown = true);
            changed();
            state::notify(&format!(
                "osada cannot tell when {} is done with {}: press \"done\" in the open files when you have closed it.",
                if it.app_name.is_empty() { "the program" } else { &it.app_name },
                it.name
            ));
        }
    }
}

/// done with: the last save up, the lock ended, the copy here put away
pub async fn finish(id: String, why: &str) -> bool {
    let Some(it) = get(&id) else { return true };
    if it.mode == "edit" {
        check(id.clone()).await;
        let Some(it) = get(&id) else { return true };
        if it.pending {
            state::notify(&format!("{}: not saved to osada yet; osada desktop keeps it and tries again.", it.name));
            return false;
        }
        if !it.token.is_empty() && !it.lost {
            if let Some(r) = state::remote() {
                let (h, t) = (it.href.clone(), it.token.clone());
                let _ = gio::spawn_blocking(move || r.unlock(&h, &t)).await;
            }
        }
    }
    let dir = it.local.parent().map(Path::to_path_buf).unwrap_or_default();
    if it.mode == "edit" {
        let day = stamp()[..10].to_string();
        let keep = data_dir().join("closed").join(day).join(&it.id);
        let _ = std::fs::create_dir_all(&keep);
        let _ = std::fs::rename(&it.local, keep.join(&it.name));
    } else {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&it.local, std::fs::Permissions::from_mode(0o600));
    }
    let _ = std::fs::remove_dir_all(&dir);
    LIST.with(|l| l.borrow_mut().remove(&id));
    changed();
    eprintln!("osada desktop: {} {why}", it.name);
    true
}

/// tests: the lock ended on osada, the app not told
pub async fn drop_lock(id: &str) -> bool {
    let Some(it) = get(id) else { return false };
    let Some(r) = state::remote() else { return false };
    let (h, t) = (it.href.clone(), it.token.clone());
    let ok = gio::spawn_blocking(move || r.unlock(&h, &t)).await.map(|x| x.is_ok()).unwrap_or(false);
    update(id, |x| x.token = "opaquelocktoken:gone".into());
    ok
}

pub async fn done(id: String) -> bool {
    finish(id, "done").await
}

pub fn again(id: &str) {
    update(id, |x| {
        x.seen = false;
        x.unknown = false;
        x.opened = now();
    });
    if let Some(it) = get(id) {
        launch(&it);
    }
    changed();
}

pub fn show(id: &str) {
    if let Some(it) = get(id) {
        if let Some(d) = it.local.parent() {
            let _ = gio::AppInfo::launch_default_for_uri(&gio::File::for_path(d).uri(), None::<&gio::AppLaunchContext>);
        }
    }
}

pub async fn finish_all() -> bool {
    let mut ok = true;
    for it in snapshot() {
        ok = finish(it.id, "finished").await && ok;
    }
    ok
}

/// after a restart: what was open, its saves up, and watched again; old put-away copies removed
pub fn start() {
    let saved: Vec<Item> = std::fs::read(state_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let server = state::cfg().server;
    for mut it in saved {
        if it.id.is_empty() || !it.local.exists() || it.server != server {
            continue;
        }
        it.opened = now();
        it.seen = false;
        it.unknown = false;
        it.lock_at = 0;
        if it.mode == "edit" {
            it.mtime = -1;
        }
        put(it);
    }
    if let Ok(rd) = std::fs::read_dir(data_dir().join("closed")) {
        for d in rd.flatten() {
            let old = d.metadata().and_then(|m| m.modified()).map(|t| t.elapsed().map(|e| e.as_secs() > KEEP_DAYS * 86400).unwrap_or(false)).unwrap_or(false);
            if old {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
    }
    if count() > 0 {
        changed();
    }
    let ticking = std::rc::Rc::new(std::cell::Cell::new(false));
    glib::timeout_add_local(Duration::from_millis(2500), move || {
        if !ticking.get() {
            ticking.set(true);
            let t = ticking.clone();
            glib::spawn_future_local(async move {
                tick().await;
                t.set(false);
            });
        }
        glib::ControlFlow::Continue
    });
}
