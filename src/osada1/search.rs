//! The search (Round 47): every file a person may open, by name and by what is in it: their own
//! home, their groups' folders, what is shared with them by name, and what is shared with everyone
//! of this instance (everyone.rs), the latter never above "internal" (classes.rs).
//!
//! A database of its own beside the files, `<data>/search.db` (made again from the files when
//! lost; never copied to other nodes): every file and folder of the homes and groups' folders
//! kept on this node (`files`), and the text that can be read out of them (`body`, FTS5): office
//! files (Word, Excel and PowerPoint's OOXML, macros or not; OpenDocument, flat ones too), RTF,
//! plain text of every common kind, HTML and XML; PDF (Round 49: osada reads it itself with the
//! pdf-extract crate, in a child process, `osada pdf-text`; pdftotext when that cannot). A change made
//! through osada is taken in seconds later (`touch`); a walk through every storage every 15
//! minutes takes in the rest (sftp mounts are not searched).
//!
//! `GET /api/search?q=&how=name|text|regex&case=1&scope=all|mine|shared|everyone&kind=&class=`:
//! name: every word in the name; text: words (or "a phrase", -left out, prefix*) in the name or
//! the contents; regex: a regular expression over the contents and the name.

use std::{
    collections::HashSet,
    io::Read,
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock},
    time::{Duration, Instant},
};

use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

use crate::osada1::{
    auth::User,
    classes,
    error::{AppError, Res},
    files,
    vfs::{Backend, FsError, RelPath},
    App,
};

/// What the index holds is read out by this version of the code: another one reads it all again.
/// 2 (Round 49): PDFs are read without pdftotext, so everything is read once more
const EXTRACT_VERSION: i64 = 2;
const FULL_EVERY: Duration = Duration::from_secs(15 * 60);
/// Kept of a file's text at most (bytes).
const TEXT_MAX: usize = 2 << 20;
const OFFICE_MAX: u64 = 64 << 20;
const PLAIN_MAX: u64 = 8 << 20;
/// Unpacked of one part of an office file at most.
const PART_MAX: usize = 128 << 20;
/// Marks around what matched in a snippet (private use: never in text the page shows otherwise).
const MARK_A: char = '\u{E000}';
const MARK_B: char = '\u{E001}';

static IDX: OnceLock<Mutex<Connection>> = OnceLock::new();
static QUEUE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static KICK: LazyLock<tokio::sync::Notify> = LazyLock::new(tokio::sync::Notify::new);

fn idx() -> Option<MutexGuard<'static, Connection>> {
    IDX.get().map(|m| m.lock().unwrap_or_else(|e| e.into_inner()))
}

fn open(path: &std::path::Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;
         CREATE TABLE IF NOT EXISTS files (id INTEGER PRIMARY KEY, store TEXT NOT NULL, path TEXT NOT NULL, name TEXT NOT NULL,
           dir INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL,
           seen INTEGER NOT NULL, UNIQUE (store, path));
         CREATE VIRTUAL TABLE IF NOT EXISTS body USING fts5(name, text, tokenize = 'unicode61 remove_diacritics 2');",
    )?;
    let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if v != EXTRACT_VERSION {
        // read everything again
        c.execute_batch(&format!("UPDATE files SET mtime = -1; PRAGMA user_version = {EXTRACT_VERSION};"))?;
    }
    Ok(c)
}

/// Started with osada: the index opened, then kept up to date.
pub fn start(app: &Arc<App>) {
    let path = app.cfg.data.join("search.db");
    match open(&path) {
        Ok(c) => {
            let _ = IDX.set(Mutex::new(c));
        }
        Err(e) => {
            tracing::warn!("the search index {}: {e}", path.display());
            return;
        }
    }
    tokio::spawn(run(app.clone()));
}

/// Something changed at `path` of `store` (a write, a delete, a move's either end): taken in soon.
pub fn touch(store: &str, path: &str) {
    if IDX.get().is_none() || store.starts_with('m') {
        return;
    }
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push((store.to_string(), path.to_string()));
    KICK.notify_one();
}

async fn run(app: Arc<App>) {
    // OSADA_SEARCH_WALK: seconds between walks (tests; 15 min)
    let every = std::env::var("OSADA_SEARCH_WALK").ok().and_then(|v| v.parse::<u64>().ok()).map(Duration::from_secs).unwrap_or(FULL_EVERY);
    tokio::time::sleep(if every < FULL_EVERY { Duration::from_secs(1) } else { Duration::from_secs(15) }).await;
    let mut last: Option<Instant> = None;
    loop {
        if last.is_none_or(|t| t.elapsed() >= every) {
            full(&app).await;
            last = Some(Instant::now());
        }
        let q: Vec<(String, String)> = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
        let mut done = HashSet::new();
        for (s, p) in q {
            if done.insert((s.clone(), p.clone())) {
                one(&app, &s, &p).await;
            }
        }
        tokio::select! {
            _ = KICK.notified() => tokio::time::sleep(Duration::from_millis(1500)).await,
            _ = tokio::time::sleep(Duration::from_secs(30)) => {}
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The storages indexed here: homes and groups' folders.
fn stores(app: &App) -> Vec<(String, Arc<dyn Backend>)> {
    let users: Vec<(i64, String)> = {
        let c = app.db.raw();
        let mut out = Vec::new();
        if let Ok(mut st) = c.prepare("SELECT id, username FROM users WHERE disabled = 0") {
            if let Ok(it) = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))) {
                out = it.filter_map(Result::ok).collect();
            }
        }
        out
    };
    let mut out: Vec<(String, Arc<dyn Backend>)> = users.into_iter().map(|(id, name)| (format!("u{id}"), files::home_backend(app, &name))).collect();
    if let Ok(rd) = std::fs::read_dir(app.cfg.data.join("groups")) {
        for e in rd.flatten() {
            let g = e.file_name().to_string_lossy().to_string();
            if g.len() == 32 && g.bytes().all(|b| b.is_ascii_hexdigit()) {
                out.push((format!("g{g}"), crate::osada1::stores::backend(app, &format!("g:{g}"), e.path())));
            }
        }
    }
    out
}

fn backend_of(app: &App, store: &str) -> Option<Arc<dyn Backend>> {
    if let Some(g) = store.strip_prefix('g') {
        return (g.len() == 32 && g.bytes().all(|b| b.is_ascii_hexdigit())).then(|| crate::osada1::stores::backend(app, &format!("g:{g}"), app.cfg.data.join("groups").join(g)));
    }
    let id: i64 = store.strip_prefix('u')?.parse().ok()?;
    let name: String = app.db.raw().query_row("SELECT username FROM users WHERE id = ?1 AND disabled = 0", [id], |r| r.get(0)).ok()?;
    Some(files::home_backend(app, &name))
}

async fn full(app: &Arc<App>) {
    let stamp = now_ms();
    let list = stores(app);
    let known: HashSet<String> = list.iter().map(|(s, _)| s.clone()).collect();
    for (store, b) in list {
        match walk(&store, b.as_ref(), &RelPath::root(), stamp).await {
            Ok(()) => forget(&store, "/", stamp),
            Err(FsError::NotFound) => forget(&store, "/", i64::MAX),
            Err(_) => {}
        }
    }
    // storages no longer here (an account gone)
    if let Some(c) = idx() {
        let had: Vec<String> = c.prepare("SELECT DISTINCT store FROM files").and_then(|mut st| st.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        drop(c);
        for s in had.into_iter().filter(|s| !known.contains(s)) {
            forget(&s, "/", i64::MAX);
        }
    }
}

/// Rows of `store` at or under `path` not seen since `stamp` go.
fn forget(store: &str, path: &str, stamp: i64) {
    let Some(c) = idx() else { return };
    let p = if path == "/" { String::new() } else { path.to_string() };
    let cond = "store = ?1 AND seen < ?3 AND (?2 = '' OR path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')";
    let _ = c.execute(&format!("DELETE FROM body WHERE rowid IN (SELECT id FROM files WHERE {cond})"), params![store, p, stamp]);
    let _ = c.execute(&format!("DELETE FROM files WHERE {cond}"), params![store, p, stamp]);
}

async fn walk(store: &str, b: &dyn Backend, top: &RelPath, stamp: i64) -> Result<(), FsError> {
    let mut dirs = vec![top.clone()];
    let mut first = true;
    while let Some(d) = dirs.pop() {
        let list = match b.list(&d).await {
            Ok(l) => l,
            Err(e) if first => return Err(e),
            Err(_) => continue,
        };
        first = false;
        // what changed since it was read, the rest only seen again
        let mut changed = Vec::new();
        if let Some(mut c) = idx() {
            let tx = c.transaction().map_err(|e| FsError::Io(e.to_string()))?;
            for e in &list {
                if e.name.ends_with(".osada-part") {
                    continue;
                }
                let Ok(p) = d.child(&e.name) else { continue };
                let ps = p.to_string();
                let had: Option<(i64, i64)> = tx.query_row("SELECT size, mtime FROM files WHERE store = ?1 AND path = ?2", params![store, ps], |r| Ok((r.get(0)?, r.get(1)?))).ok();
                if had == Some((if e.is_dir { 0 } else { e.size as i64 }, e.mtime)) {
                    let _ = tx.execute("UPDATE files SET seen = ?3 WHERE store = ?1 AND path = ?2", params![store, ps, stamp]);
                } else {
                    changed.push((p.clone(), e.clone()));
                }
                if e.is_dir {
                    dirs.push(p);
                }
            }
            let _ = tx.commit();
        }
        for (p, e) in changed {
            put(store, b, &p, &e, stamp).await;
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}

/// One file or folder read and kept.
async fn put(store: &str, b: &dyn Backend, p: &RelPath, e: &crate::osada1::vfs::Entry, stamp: i64) {
    let name = e.name.clone();
    let kind = if e.is_dir { "folder" } else { kind_of(&name) };
    let (state, text) = if e.is_dir { ("none", None) } else { read_text(b, p, &name, e.size).await };
    let Some(c) = idx() else { return };
    let ps = p.to_string();
    let r = (|| -> rusqlite::Result<()> {
        c.execute(
            "INSERT INTO files (store, path, name, dir, size, mtime, kind, state, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (store, path) DO UPDATE SET name = excluded.name, dir = excluded.dir, size = excluded.size,
               mtime = excluded.mtime, kind = excluded.kind, state = excluded.state, seen = excluded.seen",
            params![store, ps, name, e.is_dir, if e.is_dir { 0 } else { e.size as i64 }, e.mtime, kind, state, stamp],
        )?;
        let id: i64 = c.query_row("SELECT id FROM files WHERE store = ?1 AND path = ?2", params![store, ps], |r| r.get(0))?;
        c.execute("DELETE FROM body WHERE rowid = ?1", [id])?;
        c.execute("INSERT INTO body (rowid, name, text) VALUES (?1, ?2, ?3)", params![id, name, text.unwrap_or_default()])?;
        Ok(())
    })();
    if let Err(err) = r {
        tracing::warn!("search index {store}{ps}: {err}");
    }
}

async fn read_text(b: &dyn Backend, p: &RelPath, name: &str, size: u64) -> (&'static str, Option<String>) {
    let ext = ext_of(name);
    let office = is_office(&ext);
    let pdf = ext == "pdf";
    let max = if office || pdf { OFFICE_MAX } else { PLAIN_MAX };
    if !(office || pdf || plain_kind(&ext)) || size > max {
        return ("none", None);
    }
    let mut data = Vec::new();
    match b.open(p).await {
        Ok((_, mut r)) => {
            if r.as_mut().take(max).read_to_end(&mut data).await.is_err() {
                return ("error", None);
            }
        }
        Err(_) => return ("error", None),
    }
    let t = if pdf {
        pdf_text(&data).await
    } else {
        let n = name.to_string();
        tokio::task::spawn_blocking(move || text_of(&n, &data)).await.ok().flatten()
    };
    match t {
        Some(t) => ("text", Some(t)),
        None => ("none", None),
    }
}

async fn one(app: &Arc<App>, store: &str, path: &str) {
    let Some(b) = backend_of(app, store) else { return };
    let Ok(p) = RelPath::parse(path) else { return };
    let stamp = now_ms();
    match b.stat(&p).await {
        Ok(e) if e.is_dir => {
            if !p.is_root() {
                put(store, b.as_ref(), &p, &e, stamp).await;
            }
            if walk(store, b.as_ref(), &p, stamp).await.is_ok() {
                forget_under(store, &p.to_string(), stamp);
            }
        }
        Ok(mut e) => {
            e.name = p.name().unwrap_or_default().to_string();
            put(store, b.as_ref(), &p, &e, stamp).await;
        }
        Err(FsError::NotFound) => forget(store, &p.to_string(), i64::MAX),
        Err(_) => {}
    }
}

/// What is under a folder (not the folder) not seen since `stamp` goes.
fn forget_under(store: &str, path: &str, stamp: i64) {
    let Some(c) = idx() else { return };
    let p = if path == "/" { String::new() } else { path.to_string() };
    let cond = "store = ?1 AND seen < ?3 AND substr(path, 1, length(?2) + 1) = ?2 || '/'";
    let _ = c.execute(&format!("DELETE FROM body WHERE rowid IN (SELECT id FROM files WHERE {cond})"), params![store, p, stamp]);
    let _ = c.execute(&format!("DELETE FROM files WHERE {cond}"), params![store, p, stamp]);
}

// ---- what kind a file is, and its text -------------------------------------------------------

fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

pub fn kind_of(name: &str) -> &'static str {
    match ext_of(name).as_str() {
        "doc" | "docx" | "docm" | "dotx" | "dotm" | "odt" | "ott" | "fodt" | "rtf" | "pages" | "wpd" | "wps" => "document",
        "xls" | "xlsx" | "xlsm" | "xltx" | "xltm" | "xlsb" | "ods" | "ots" | "fods" | "csv" | "tsv" | "numbers" => "spreadsheet",
        "ppt" | "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" | "odp" | "otp" | "fodp" | "key" => "presentation",
        "pdf" => "pdf",
        "txt" | "md" | "markdown" | "log" | "json" | "xml" | "html" | "htm" | "yaml" | "yml" | "toml" | "ini" | "conf" | "cfg" | "sh" | "py" | "rs" | "js"
        | "ts" | "css" | "c" | "h" | "cpp" | "hpp" | "java" | "go" | "sql" | "tex" | "srt" | "vtt" | "ics" | "vcf" | "eml" | "rst" | "adoc" | "org" => "text",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff" | "svg" | "avif" | "raw" | "cr2" | "nef" | "dng" => "picture",
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "opus" | "aac" => "audio",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" => "video",
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst" => "archive",
        _ => "other",
    }
}

fn is_office(ext: &str) -> bool {
    matches!(
        ext,
        "docx" | "docm" | "dotx" | "dotm" | "xlsx" | "xlsm" | "xltx" | "xltm" | "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" | "odt" | "ott" | "ods" | "ots" | "odp" | "otp" | "odg" | "otg"
            | "fodt" | "fods" | "fodp" | "fodg" | "rtf"
    )
}

fn plain_kind(ext: &str) -> bool {
    kind_of(&format!("x.{ext}")) == "text" || matches!(ext, "csv" | "tsv" | "svg")
}

/// The text of a file, from its name and bytes; None when it has none to read.
pub fn text_of(name: &str, data: &[u8]) -> Option<String> {
    let ext = ext_of(name);
    let t = match ext.as_str() {
        "docx" | "docm" | "dotx" | "dotm" => word(data)?,
        "xlsx" | "xlsm" | "xltx" | "xltm" => sheets(data)?,
        "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" => slides(data)?,
        "odt" | "ott" | "ods" | "ots" | "odp" | "otp" | "odg" | "otg" => {
            let z = Zip::new(data)?;
            xml_text(&z.text("content.xml")?, ODF_LINES, ODF_SPACES)
        }
        "fodt" | "fods" | "fodp" | "fodg" => xml_text(&String::from_utf8_lossy(data), ODF_LINES, ODF_SPACES),
        "html" | "htm" | "xml" | "svg" => xml_text(&String::from_utf8_lossy(data), HTML_LINES, &[]),
        "rtf" => rtf_text(&String::from_utf8_lossy(data)),
        _ => {
            if data.iter().take(8192).any(|b| *b == 0) {
                return None;
            }
            String::from_utf8_lossy(data).into_owned()
        }
    };
    let t = squeeze(&t);
    (!t.is_empty()).then_some(t)
}

/// Runs of spaces as one, at most one empty line, cut at TEXT_MAX.
fn squeeze(t: &str) -> String {
    let mut out = String::with_capacity(t.len().min(TEXT_MAX));
    let (mut sp, mut nl) = (false, 0);
    for ch in t.chars() {
        if out.len() >= TEXT_MAX {
            break;
        }
        match ch {
            '\n' | '\r' => {
                sp = false;
                nl += 1;
            }
            c if c.is_whitespace() => sp = true,
            c => {
                if nl > 0 && !out.is_empty() {
                    out.push_str(if nl > 1 { "\n\n" } else { "\n" });
                } else if sp && !out.is_empty() {
                    out.push(' ');
                }
                sp = false;
                nl = 0;
                out.push(c);
            }
        }
    }
    out
}

/// A zip (OOXML, ODF): its central directory read, parts unpacked on asking.
struct Zip<'a> {
    data: &'a [u8],
    entries: Vec<(String, u16, usize, usize)>,
}

fn u16le(d: &[u8], i: usize) -> Option<usize> {
    d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
}
fn u32le(d: &[u8], i: usize) -> Option<usize> {
    d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

impl<'a> Zip<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let last = data.len().checked_sub(22)?;
        let e = (last.saturating_sub(65_557)..=last).rev().find(|i| data.get(*i..*i + 4) == Some(b"PK\x05\x06"))?;
        let n = u16le(data, e + 10)?;
        let mut p = u32le(data, e + 16)?;
        let mut entries = Vec::new();
        for _ in 0..n {
            if data.get(p..p + 4) != Some(b"PK\x01\x02") {
                break;
            }
            let method = u16le(data, p + 10)? as u16;
            let comp = u32le(data, p + 20)?;
            let (nl, xl, cl) = (u16le(data, p + 28)?, u16le(data, p + 30)?, u16le(data, p + 32)?);
            let off = u32le(data, p + 42)?;
            let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nl)?).into_owned();
            entries.push((name, method, comp, off));
            p += 46 + nl + xl + cl;
        }
        Some(Zip { data, entries })
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.0.as_str())
    }

    fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        let (_, method, comp, off) = self.entries.iter().find(|e| e.0 == name)?;
        let d = self.data;
        if d.get(*off..*off + 4) != Some(b"PK\x03\x04") {
            return None;
        }
        let start = off + 30 + u16le(d, off + 26)? + u16le(d, off + 28)?;
        let raw = d.get(start..start.checked_add(*comp)?)?;
        match method {
            0 => Some(raw[..raw.len().min(PART_MAX)].to_vec()),
            8 => {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(raw).take(PART_MAX as u64).read_to_end(&mut out).ok()?;
                Some(out)
            }
            _ => None,
        }
    }

    fn text(&self, name: &str) -> Option<String> {
        self.bytes(name).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Parts like `dir/stemN.xml`, by their number.
    fn numbered(&self, dir: &str, stem: &str) -> Vec<String> {
        let mut v: Vec<(u32, String)> = self
            .names()
            .filter_map(|n| {
                let rest = n.strip_prefix(dir)?.strip_prefix(stem)?.strip_suffix(".xml")?;
                rest.parse::<u32>().ok().map(|k| (k, n.to_string()))
            })
            .collect();
        v.sort();
        v.into_iter().map(|(_, n)| n).collect()
    }
}

const ODF_LINES: &[&str] = &["text:p", "text:h", "table:table-row", "text:list-item", "draw:page"];
const ODF_SPACES: &[&str] = &["text:s", "text:tab", "text:line-break", "table:table-cell", "table:covered-table-cell"];
const HTML_LINES: &[&str] = &["p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "title", "section", "article", "td", "th"];

/// Text of XML: tags out, entities read; a line break at the end of `lines`, a space at `spaces`.
fn xml_text(x: &str, lines: &[&str], spaces: &[&str]) -> String {
    let mut out = String::with_capacity(x.len() / 3);
    let mut rest = x;
    while let Some(i) = rest.find('<') {
        unescape_into(&rest[..i], &mut out);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix("![CDATA[") {
            let end = r.find("]]>").unwrap_or(r.len());
            out.push_str(&r[..end]);
            rest = &r[(end + 3).min(r.len())..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("!--") {
            rest = &r[r.find("-->").map_or(r.len(), |e| e + 3)..];
            continue;
        }
        let Some(j) = rest.find('>') else { break };
        let tag = &rest[..j];
        rest = &rest[j + 1..];
        let closing = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        if lines.contains(&name) && (closing || tag.ends_with('/') || name == "br") {
            out.push('\n');
        } else if spaces.contains(&name) {
            out.push(' ');
        }
        // what scripts and styles hold is not text
        if !closing && (name.eq_ignore_ascii_case("script") || name.eq_ignore_ascii_case("style")) && !tag.ends_with('/') {
            let end = format!("</{name}");
            rest = &rest[rest.find(&end).unwrap_or(rest.len())..];
        }
    }
    unescape_into(rest, &mut out);
    out
}

fn unescape_into(s: &str, out: &mut String) {
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // (by bytes: the twelfth may be in the middle of a letter; Round 66)
        let Some(j) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..j];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[j + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
}

fn word(data: &[u8]) -> Option<String> {
    let z = Zip::new(data)?;
    let mut out = xml_text(&z.text("word/document.xml")?, &["w:p"], &["w:tab", "w:br", "w:cr"]);
    for n in z.names().filter(|n| n.starts_with("word/") && ["header", "footer", "footnotes", "endnotes", "comments"].iter().any(|k| n[5..].starts_with(k)) && n.ends_with(".xml")).map(str::to_string).collect::<Vec<_>>() {
        if let Some(x) = z.text(&n) {
            out.push_str(&xml_text(&x, &["w:p"], &["w:tab", "w:br", "w:cr"]));
        }
    }
    Some(out)
}

fn slides(data: &[u8]) -> Option<String> {
    let z = Zip::new(data)?;
    let mut out = String::new();
    let parts: Vec<String> = z.numbered("ppt/slides/", "slide").into_iter().chain(z.numbered("ppt/notesSlides/", "notesSlide")).collect();
    if parts.is_empty() {
        return None;
    }
    for n in parts {
        if let Some(x) = z.text(&n) {
            out.push_str(&xml_text(&x, &["a:p"], &["a:br", "a:tab"]));
        }
    }
    Some(out)
}

fn attr<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let k = format!(" {name}=\"");
    let i = head.find(&k)? + k.len();
    let rest = &head[i..];
    Some(&rest[..rest.find('"')?])
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = s.find(a)? + a.len();
    let rest = &s[i..];
    Some(&rest[..rest.find(b)?])
}

fn sheets(data: &[u8]) -> Option<String> {
    let z = Zip::new(data)?;
    let shared: Vec<String> = z
        .text("xl/sharedStrings.xml")
        .map(|x| {
            let mut v = Vec::new();
            let mut rest = x.as_str();
            while let Some(i) = rest.find("<si") {
                let r = &rest[i..];
                let end = r.find("</si>").map_or(r.len(), |e| e + 5);
                // the phonetic runs (rPh) are not the cell's text
                let seg = &r[..end];
                let seg = match seg.find("<rPh") {
                    Some(k) => &seg[..k],
                    None => seg,
                };
                v.push(xml_text(seg, &[], &[]));
                rest = &r[end..];
            }
            v
        })
        .unwrap_or_default();
    let mut out = String::new();
    if let Some(wb) = z.text("xl/workbook.xml") {
        let mut rest = wb.as_str();
        while let Some(i) = rest.find("<sheet ") {
            let r = &rest[i..];
            let end = r.find('>').unwrap_or(r.len());
            if let Some(n) = attr(&r[..end], "name") {
                unescape_into(n, &mut out);
                out.push('\n');
            }
            rest = &r[end..];
        }
    }
    for n in z.numbered("xl/worksheets/", "sheet") {
        let Some(x) = z.text(&n) else { continue };
        let mut rest = x.as_str();
        loop {
            let c = rest.find("<c ");
            let row = rest.find("</row>");
            match (c, row) {
                (None, None) => break,
                (Some(ci), Some(ri)) if ri < ci => {
                    out.push('\n');
                    rest = &rest[ri + 6..];
                    continue;
                }
                (None, Some(ri)) => {
                    out.push('\n');
                    rest = &rest[ri + 6..];
                    continue;
                }
                _ => {}
            }
            rest = &rest[c.unwrap_or(0)..];
            let Some(he) = rest.find('>') else { break };
            let head = &rest[..he];
            if head.ends_with('/') {
                rest = &rest[he + 1..];
                continue;
            }
            let end = rest.find("</c>").unwrap_or(rest.len());
            let body = &rest[he + 1..end.max(he + 1)];
            let v = between(body, "<v>", "</v>");
            let val = match attr(head, "t") {
                Some("s") => v.and_then(|v| v.trim().parse::<usize>().ok()).and_then(|i| shared.get(i)).cloned(),
                Some("inlineStr") => Some(xml_text(body, &[], &[])),
                Some("b") => v.map(|v| if v.trim() == "1" { "TRUE".to_string() } else { "FALSE".to_string() }),
                _ => v.map(|v| {
                    let mut s = String::new();
                    unescape_into(v, &mut s);
                    s
                }),
            };
            if let Some(val) = val.filter(|s| !s.is_empty()) {
                out.push_str(&val);
                out.push('\t');
            }
            rest = &rest[(end + 4).min(rest.len())..];
        }
        out.push('\n');
    }
    Some(out)
}

/// RTF's text: control words and the font, colour and style tables left out.
fn rtf_text(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    let mut skip_depth: Option<usize> = None;
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            b'{' => {
                depth += 1;
                if skip_depth.is_none() {
                    let rest = &s[i + 1..];
                    if ["\\fonttbl", "\\colortbl", "\\stylesheet", "\\*", "\\info", "\\pict", "\\listtable", "\\listoverridetable"].iter().any(|k| rest.starts_with(k)) {
                        skip_depth = Some(depth);
                    }
                }
                i += 1;
            }
            b'}' => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'\\' => {
                let j = i + 1;
                if j >= b.len() {
                    break;
                }
                if b[j] == b'\'' {
                    if skip_depth.is_none() {
                        if let Some(h) = s.get(j + 1..j + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                            out.push(cp1252(h));
                        }
                    }
                    i = j + 3;
                } else if b[j].is_ascii_alphabetic() {
                    let mut k = j;
                    while k < b.len() && b[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    let word = &s[j..k];
                    let ns = k;
                    if k < b.len() && (b[k] == b'-' || b[k].is_ascii_digit()) {
                        k += 1;
                        while k < b.len() && b[k].is_ascii_digit() {
                            k += 1;
                        }
                    }
                    let num = &s[ns..k];
                    if k < b.len() && b[k] == b' ' {
                        k += 1;
                    }
                    if skip_depth.is_none() {
                        match word {
                            "par" | "line" | "row" | "sect" | "page" => out.push('\n'),
                            "tab" | "cell" => out.push(' '),
                            "u" => {
                                if let Some(c) = num.parse::<i32>().ok().map(|n| if n < 0 { n + 65536 } else { n }).and_then(|n| char::from_u32(n as u32)) {
                                    out.push(c);
                                    // the stand-in character after it
                                    if k < b.len() && b[k] != b'\\' && b[k] != b'{' && b[k] != b'}' {
                                        k += 1;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    i = k;
                } else {
                    if skip_depth.is_none() && matches!(b[j], b'\\' | b'{' | b'}') {
                        out.push(b[j] as char);
                    }
                    i = j + 1;
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                let ch_len = s.get(i..).and_then(|r| r.chars().next()).map_or(1, char::len_utf8);
                if skip_depth.is_none() {
                    if let Some(c) = s.get(i..i + ch_len) {
                        out.push_str(c);
                    }
                }
                i += ch_len;
            }
        }
    }
    out
}

/// A byte of Windows-1252 (RTF's \'hh), as near as Latin-1 gets it; 1250's letters are \u.
fn cp1252(b: u8) -> char {
    match b {
        0x80 => '€',
        0x91 | 0x92 => '\'',
        0x93 | 0x94 => '"',
        0x96 | 0x97 => '-',
        _ => b as char,
    }
}

fn pdftotext() -> Option<&'static str> {
    ["/usr/bin/pdftotext", "/usr/local/bin/pdftotext"].into_iter().find(|p| std::path::Path::new(p).exists())
}

/// How long one PDF may take, in the child and in all.
const PDF_SECS: u64 = 30;

/// A PDF's text: read by this program itself (pdf-extract) in a child process (`osada pdf-text`,
/// [`pdf_text_child`]), so a PDF that makes the reader panic, loop or eat memory costs that child
/// only; pdftotext, when it is installed, for the PDFs pdf-extract cannot read.
async fn pdf_text(data: &[u8]) -> Option<String> {
    if let Some(t) = pdf_text_self(data).await {
        return Some(t);
    }
    pdf_text_poppler(data).await
}

async fn pdf_text_self(data: &[u8]) -> Option<String> {
    use tokio::io::AsyncWriteExt;
    // the running program, even when its file was replaced since it started
    let mut cmd = tokio::process::Command::new("/proc/self/exe");
    cmd.arg("pdf-text")
        .kill_on_drop(true)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("search: osada pdf-text: {err}");
            return None;
        }
    };
    let mut stdin = child.stdin.take()?;
    let data = data.to_vec();
    let feed = tokio::spawn(async move {
        let _ = stdin.write_all(&data).await;
    });
    let o = tokio::time::timeout(Duration::from_secs(PDF_SECS + 5), child.wait_with_output()).await.ok()?.ok()?;
    feed.abort();
    if !o.status.success() {
        return None;
    }
    let t = squeeze(&String::from_utf8_lossy(&o.stdout));
    (!t.is_empty()).then_some(t)
}

/// `osada pdf-text`: a PDF on stdin, its text on stdout (exit 1 when there is none). At most
/// 1 GiB of memory and 30 s of processor time.
pub fn pdf_text_child() -> i32 {
    use std::io::Write;
    // a PDF the reader cannot take may make it panic: no message for that
    std::panic::set_hook(Box::new(|_| {}));
    unsafe {
        let mem = libc::rlimit { rlim_cur: 1 << 30, rlim_max: 1 << 30 };
        libc::setrlimit(libc::RLIMIT_AS, &mem);
        let cpu = libc::rlimit { rlim_cur: PDF_SECS, rlim_max: PDF_SECS + 2 };
        libc::setrlimit(libc::RLIMIT_CPU, &cpu);
    }
    let mut data = Vec::new();
    if std::io::stdin().take(OFFICE_MAX).read_to_end(&mut data).is_err() {
        return 1;
    }
    match pdf_extract_text(&data) {
        Some(t) => {
            let mut o = std::io::stdout().lock();
            if o.write_all(t.as_bytes()).and_then(|_| o.flush()).is_err() {
                return 1;
            }
            0
        }
        None => 1,
    }
}

/// pdf-extract over a PDF in memory; None when it fails, panics or finds no text.
pub fn pdf_extract_text(data: &[u8]) -> Option<String> {
    let r = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(data));
    let t = squeeze(&r.ok()?.ok()?);
    (!t.is_empty()).then(|| {
        let mut t = t;
        if t.len() > TEXT_MAX {
            let mut cut = TEXT_MAX;
            while !t.is_char_boundary(cut) {
                cut -= 1;
            }
            t.truncate(cut);
        }
        t
    })
}

async fn pdf_text_poppler(data: &[u8]) -> Option<String> {
    let bin = pdftotext()?;
    let dir = std::env::temp_dir().join(format!("osada-pdf-{}", crate::osada1::crypto::random_token(8)));
    tokio::fs::create_dir(&dir).await.ok()?;
    let f = dir.join("in.pdf");
    let out = async {
        tokio::fs::write(&f, data).await.ok()?;
        let mut cmd = tokio::process::Command::new(bin);
        cmd.arg("-q").arg("-enc").arg("UTF-8").arg(&f).arg("-").kill_on_drop(true).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let o = tokio::time::timeout(Duration::from_secs(PDF_SECS), cmd.output()).await.ok()?.ok()?;
        o.status.success().then(|| squeeze(&String::from_utf8_lossy(&o.stdout)))
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&dir).await;
    out.filter(|t| !t.is_empty())
}

// ---- asking ----------------------------------------------------------------------------------

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/search", get(search))
}

/// Somewhere a person reaches files: a storage and the part of it.
struct Place {
    store: String,
    /// "/" or "/a/b"
    prefix: String,
    loc: String,
    ceiling: u8,
    label: String,
    owner: String,
    scope: &'static str,
}

impl Place {
    fn rel(&self, path: &str) -> Option<String> {
        if self.prefix == "/" {
            return Some(path.to_string());
        }
        if path == self.prefix {
            return Some("/".into());
        }
        path.strip_prefix(&self.prefix).filter(|r| r.starts_with('/')).map(str::to_string)
    }
}

fn places(app: &App, user: &User) -> Res<Vec<Place>> {
    let people = crate::osada1::users::people_index(app);
    let display = |u: &str| people.iter().find(|p| p.username == u).map(|p| p.display.clone()).unwrap_or_else(|| u.to_string());
    let me = display(&user.username);
    let mut out = vec![Place { store: format!("u{}", user.id), prefix: "/".into(), loc: "home".into(), ceiling: classes::BY_NAME, label: "home".into(), owner: me.clone(), scope: "mine" }];
    let sub: Option<String> = app.db.opt(|c| c.query_row("SELECT sub FROM users WHERE id = ?1", [user.id], |r| r.get(0)))?.flatten();
    if let (Some(b), Some(s)) = (&app.bridge, sub) {
        for (gid, name) in b.groups_of(&s) {
            out.push(Place { store: format!("g{gid}"), prefix: "/".into(), loc: format!("g{gid}"), ceiling: classes::BY_NAME, label: name.clone(), owner: name, scope: "mine" });
        }
    }
    let (shares, gshares) = app.db.with(|c| {
        let mut st = c.prepare(
            "SELECT s.id, s.owner_id, o.username, s.path FROM shares s JOIN users o ON o.id = s.owner_id
             WHERE s.recipient_id = ?1 AND o.disabled = 0 AND s.mount_id IS NULL",
        )?;
        let a = st.query_map([user.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut st = c.prepare("SELECT s.id, s.group_id, IFNULL(u.username, ''), s.path FROM group_shares s LEFT JOIN users u ON u.id = s.by_id WHERE s.recipient_id = ?1 AND IFNULL(u.disabled, 0) = 0")?;
        let b = st.query_map([user.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((a, b))
    })?;
    let name_of = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    for (id, owner, oname, path) in shares {
        out.push(Place { store: files::store_id(owner, None), prefix: path.clone(), loc: format!("s{id}"), ceiling: classes::BY_NAME, label: name_of(&path), owner: display(&oname), scope: "shared" });
    }
    for (id, gid, by, path) in gshares {
        out.push(Place { store: format!("g{gid}"), prefix: path.clone(), loc: format!("s-{id}"), ceiling: classes::BY_NAME, label: name_of(&path), owner: display(&by), scope: "shared" });
    }
    for r in crate::osada1::everyone::all(app)? {
        if r.mount.is_some() {
            continue;
        }
        out.push(Place { store: r.store(), prefix: r.path.clone(), loc: format!("e{}", r.id), ceiling: classes::BY_EVERYONE, label: name_of(&r.path), owner: display(&r.owner), scope: "everyone" });
    }
    Ok(out)
}

#[derive(Deserialize)]
struct SearchQ {
    #[serde(default)]
    q: String,
    how: Option<String>,
    case: Option<String>,
    scope: Option<String>,
    kind: Option<String>,
    class: Option<String>,
    limit: Option<usize>,
}

struct Row {
    store: String,
    path: String,
    name: String,
    dir: bool,
    size: i64,
    mtime: i64,
    kind: String,
    snippet: Option<String>,
}

/// An FTS5 query of what was typed: words (each a prefix), "phrases", -left out.
fn fts_query(q: &str) -> Option<String> {
    let mut pos = Vec::new();
    let mut neg = Vec::new();
    let mut rest = q.trim();
    while !rest.is_empty() {
        let not = rest.starts_with('-');
        if not {
            rest = &rest[1..];
        }
        let (tok, phrase) = if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            let t = &r[..end];
            rest = r.get(end + 1..).unwrap_or("");
            (t.to_string(), true)
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let t = &rest[..end];
            rest = &rest[end..];
            (t.to_string(), false)
        };
        rest = rest.trim_start();
        let words: Vec<String> = tok.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
        if words.is_empty() {
            continue;
        }
        let e = if phrase { format!("\"{}\"", words.join(" ")) } else { words.iter().map(|w| format!("\"{w}\"*")).collect::<Vec<_>>().join(" ") };
        if not {
            neg.push(e);
        } else {
            pos.push(e);
        }
    }
    if pos.is_empty() {
        return None;
    }
    let mut s = pos.join(" AND ");
    for n in neg {
        s = format!("({s}) NOT {n}");
    }
    Some(s)
}

/// Around the first match of `re` in `text`, the match marked.
fn snippet_at(text: &str, start: usize, end: usize) -> String {
    let mut a = start.saturating_sub(90);
    while !text.is_char_boundary(a) {
        a -= 1;
    }
    let mut b = (end + 160).min(text.len());
    while !text.is_char_boundary(b) {
        b += 1;
    }
    let mut end = end.min(b);
    while !text.is_char_boundary(end) {
        end += 1;
    }
    format!("{}{}{MARK_A}{}{MARK_B}{}{}", if a > 0 { "…" } else { "" }, &text[a..start], &text[start..end], &text[end..b], if b < text.len() { "…" } else { "" })
}

fn rows_in(c: &Connection, p: &Place, with_text: bool) -> rusqlite::Result<Vec<(Row, Option<String>)>> {
    let pre = if p.prefix == "/" { String::new() } else { p.prefix.clone() };
    let sql = format!(
        "SELECT f.store, f.path, f.name, f.dir, f.size, f.mtime, f.kind{} FROM files f{} WHERE f.store = ?1 AND (?2 = '' OR f.path = ?2 OR substr(f.path, 1, length(?2) + 1) = ?2 || '/')",
        if with_text { ", b.text" } else { "" },
        if with_text { " LEFT JOIN body b ON b.rowid = f.id" } else { "" }
    );
    let mut st = c.prepare_cached(&sql)?;
    let v = st
        .query_map(params![p.store, pre], |r| {
            Ok((
                Row { store: r.get(0)?, path: r.get(1)?, name: r.get(2)?, dir: r.get(3)?, size: r.get(4)?, mtime: r.get(5)?, kind: r.get(6)?, snippet: None },
                if with_text { r.get::<_, Option<String>>(7)? } else { None },
            ))
        })?
        .collect();
    v
}

async fn search(State(app): State<Arc<App>>, user: User, Query(q): Query<SearchQ>) -> Res<Json<Value>> {
    let how = q.how.clone().unwrap_or_else(|| "name".into());
    let scope = q.scope.clone().unwrap_or_else(|| "all".into());
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let case = q.case.as_deref().is_some_and(|c| c == "1" || c == "true");
    let places: Vec<Place> = places(&app, &user)?.into_iter().filter(|p| scope == "all" || p.scope == scope).collect();
    if IDX.get().is_none() {
        return Err(AppError::new(axum::http::StatusCode::SERVICE_UNAVAILABLE, "the search index is not there"));
    }
    let re = if how == "regex" {
        if q.q.trim().is_empty() {
            return Err(AppError::bad("a regular expression to look for"));
        }
        Some(regex::RegexBuilder::new(&q.q).case_insensitive(!case).size_limit(4 << 20).dfa_size_limit(4 << 20).build().map_err(|e| AppError::bad(format!("not a regular expression: {e}")))?)
    } else {
        None
    };
    let fts = if how == "text" { Some(fts_query(&q.q).ok_or_else(|| AppError::bad("words to look for"))?) } else { None };
    crate::activity::record(3, "files", "search", &user.username, &q.q, json!({ "how": how, "scope": scope }), None);
    let words: Vec<String> = q.q.to_lowercase().split_whitespace().map(str::to_string).collect();
    let started = Instant::now();
    let kind = q.kind.clone().filter(|k| !k.is_empty());
    let class_want = q.class.clone().filter(|k| !k.is_empty());
    let out = tokio::task::spawn_blocking(move || -> Res<Value> {
        let c = idx().ok_or_else(AppError::not_found)?;
        let mut hits: Vec<(usize, Row)> = Vec::new();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        let mut partial = false;
        // which place a row is reached through: the first that holds it
        let place_of = |r: &Row| places.iter().position(|p| p.store == r.store && p.rel(&r.path).is_some());
        if let Some(fq) = &fts {
            let mut st = c.prepare("SELECT f.store, f.path, f.name, f.dir, f.size, f.mtime, f.kind, snippet(body, 1, char(57344), char(57345), '…', 24) FROM body JOIN files f ON f.id = body.rowid WHERE body MATCH ?1 ORDER BY rank LIMIT 20000")?;
            let rows = st.query_map([fq], |r| Ok(Row { store: r.get(0)?, path: r.get(1)?, name: r.get(2)?, dir: r.get(3)?, size: r.get(4)?, mtime: r.get(5)?, kind: r.get(6)?, snippet: r.get(7)? }))?;
            for r in rows.flatten() {
                if let Some(i) = place_of(&r) {
                    hits.push((i, r));
                }
            }
        } else {
            for (i, p) in places.iter().enumerate() {
                for (mut r, text) in rows_in(&c, p, re.is_some())? {
                    if let Some(re) = &re {
                        if started.elapsed() > Duration::from_secs(8) {
                            partial = true;
                            break;
                        }
                        if let Some(m) = text.as_deref().and_then(|t| re.find(t).map(|m| (t, m.start(), m.end()))) {
                            r.snippet = Some(snippet_at(m.0, m.1, m.2));
                        } else if !re.is_match(&r.name) {
                            continue;
                        }
                    } else {
                        let n = r.name.to_lowercase();
                        if !words.iter().all(|w| n.contains(w.as_str())) {
                            continue;
                        }
                    }
                    hits.push((i, r));
                }
            }
            hits.sort_by(|a, b| b.1.mtime.cmp(&a.1.mtime));
        }
        let mut list = Vec::new();
        let mut more = false;
        for (i, r) in hits {
            if !seen.insert((r.store.clone(), r.path.clone())) {
                continue;
            }
            let p = &places[i];
            let l = classes::level(&r.store, &r.path);
            if l > p.ceiling {
                continue;
            }
            if kind.as_deref().is_some_and(|k| k != r.kind) {
                continue;
            }
            match class_want.as_deref() {
                Some("none") if l != classes::NONE => continue,
                Some("any") if l == classes::NONE => continue,
                Some(w) if w != "none" && w != "any" && classes::parse(w) != Some(l) => continue,
                _ => {}
            }
            if list.len() >= limit {
                more = true;
                break;
            }
            let rel = p.rel(&r.path).unwrap_or_else(|| "/".into());
            let parent = rel.rsplit_once('/').map(|(a, _)| a).unwrap_or("");
            list.push(json!({
                "loc": p.loc, "path": rel, "name": r.name, "dir": r.dir, "size": r.size, "mtime": r.mtime, "kind": r.kind,
                "class": classes::name(l), "where": p.label, "in": if parent.is_empty() { "/" } else { parent }, "owner": p.owner, "scope": p.scope,
                "snippet": r.snippet,
            }));
        }
        let (n, texts): (i64, i64) = c.query_row("SELECT count(*), count(*) FILTER (WHERE state = 'text') FROM files", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or((0, 0));
        Ok(json!({ "hits": list, "more": more, "partial": partial, "indexed": n, "with_text": texts, "pdf": true, "ms": started.elapsed().as_millis() as u64 }))
    })
    .await
    .map_err(|e| AppError::bad(e.to_string()))??;
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A zip of (name, text) parts, deflated.
    fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, text) in parts {
            let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(text.as_bytes()).unwrap();
            let data = e.finish().unwrap();
            let off = out.len() as u32;
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&[20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(text.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&data);
            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&[20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(text.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&[0; 12]);
            cd.extend_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
        out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn office_files_give_their_text() {
        let docx = zip(&[
            ("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>Hel</w:t></w:r><w:r><w:t>lo &amp; ahoj</w:t></w:r></w:p><w:p><w:r><w:t>Příliš žluťoučký</w:t></w:r><w:tab/><w:r><w:t>kůň</w:t></w:r></w:p></w:body></w:document>"),
            ("word/footer1.xml", "<w:ftr><w:p><w:r><w:t>page footer</w:t></w:r></w:p></w:ftr>"),
        ]);
        let t = text_of("a.docx", &docx).unwrap();
        assert_eq!(t, "Hello & ahoj\nPříliš žluťoučký kůň\npage footer");
        let xlsm = zip(&[
            ("xl/workbook.xml", "<workbook><sheets><sheet name=\"Budget 2026\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"),
            ("xl/sharedStrings.xml", "<sst><si><t>Item</t></si><si><r><t>Rent</t></r><r><t> &lt;flat&gt;</t></r></si><si><t>漢</t><rPh><t>かん</t></rPh></si></sst>"),
            ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\" t=\"inlineStr\"><is><t>Amount</t></is></c></row><row r=\"2\"><c r=\"A2\" t=\"s\"><v>1</v></c><c r=\"B2\"><f>SUM(1,2)</f><v>1250.5</v></c><c r=\"C2\" s=\"1\"/><c r=\"D2\" t=\"s\"><v>2</v></c></row></sheetData></worksheet>"),
            ("xl/vbaProject.bin", "\u{0}\u{1}binary"),
        ]);
        let t = text_of("Budget.xlsm", &xlsm).unwrap();
        assert!(t.contains("Budget 2026"), "{t}");
        assert!(t.contains("Item Amount\nRent <flat> 1250.5 漢"), "{t}");
        assert!(!t.contains("SUM") && !t.contains("かん"), "{t}");
        let ods = zip(&[("content.xml", "<office:document-content><office:body><office:spreadsheet><table:table><table:table-row><table:table-cell><text:p>Faktura</text:p></table:table-cell><table:table-cell><text:p>č. 42</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>")]);
        assert_eq!(text_of("x.ods", &ods).unwrap(), "Faktura\nč. 42");
        let pptx = zip(&[
            ("ppt/slides/slide2.xml", "<p:sld><a:p><a:r><a:t>second</a:t></a:r></a:p></p:sld>"),
            ("ppt/slides/slide10.xml", "<p:sld><a:p><a:r><a:t>tenth</a:t></a:r></a:p></p:sld>"),
            ("ppt/slides/slide1.xml", "<p:sld><a:p><a:r><a:t>first</a:t></a:r></a:p></p:sld>"),
        ]);
        assert_eq!(text_of("s.pptx", &pptx).unwrap(), "first\nsecond\ntenth");
        assert_eq!(text_of("r.rtf", br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}\f0 Hello \b bold\b0\par P\u345?\'edli\u353? {\*\generator x}end}").unwrap(), "Hello bold\nPříliš end");
        assert_eq!(text_of("n.md", "# Title\n\nsome  text".as_bytes()).unwrap(), "# Title\n\nsome text");
        assert!(text_of("b.txt", b"ab\0cd").is_none());
        assert!(text_of("broken.docx", b"not a zip").is_none());
        assert_eq!(text_of("p.html", b"<html><head><style>p{}</style><script>var a=1;</script></head><body><p>one</p><p>two &#x10D;</p></body></html>").unwrap(), "one\ntwo č");
        assert_eq!(kind_of("A.XLSM"), "spreadsheet");
        assert_eq!(kind_of("noext"), "other");
    }

    #[test]
    fn what_is_typed_becomes_a_query() {
        assert_eq!(fts_query("budget 2026").unwrap(), "\"budget\"* AND \"2026\"*");
        assert_eq!(fts_query("\"exact words\" -draft").unwrap(), "(\"exact words\") NOT \"draft\"*");
        assert_eq!(fts_query("a-b").unwrap(), "\"a\"* \"b\"*");
        assert!(fts_query("  -x ").is_none());
        assert!(fts_query("\"\" ;;").is_none());
        let s = snippet_at("the quick brown fox", 4, 9);
        assert_eq!(s, "the \u{E000}quick\u{E001} brown fox");
    }

    #[test]
    fn the_index_finds_words_without_their_accents() {
        let dir = std::env::temp_dir().join(format!("osada-search-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = open(&dir.join("s.db")).unwrap();
        c.execute("INSERT INTO files (store, path, name, dir, size, mtime, kind, state, seen) VALUES ('u1', '/a.docx', 'a.docx', 0, 1, 1, 'document', 'text', 1)", []).unwrap();
        c.execute("INSERT INTO body (rowid, name, text) VALUES (1, 'a.docx', 'Příliš žluťoučký kůň úpěl')", []).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM body WHERE body MATCH ?1", [fts_query("zlutoucky KUN").unwrap()], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        let n: i64 = c.query_row("SELECT count(*) FROM body WHERE body MATCH ?1", [fts_query("zlut").unwrap()], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        let n: i64 = c.query_row("SELECT count(*) FROM body WHERE body MATCH ?1", [fts_query("kun -upel").unwrap()], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        drop(c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
