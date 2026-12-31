//! WebDAV (Round 40): a person's files for programs and file managers at `/dav/` (GNOME Files and
//! KDE's Dolphin: `davs://<user>@<host>/dav/`; Windows, macOS, LibreOffice's remote files; the
//! desktop app). Classes 1 and 2: PROPFIND, GET, PUT, DELETE, MKCOL, COPY, MOVE, PROPPATCH (taken,
//! kept nowhere, except a modification time), LOCK and UNLOCK (locks.rs).
//!
//! The top folder holds the person's places as the files page names them: `Home`, their groups'
//! folders, their mounts, and `Shared with me` with what others shared with them. `/dav/~<loc>/…`
//! reaches a place by its id instead (`~home`, `~g<id>`, `~m<id>`, `~s<id>`), for the desktop app,
//! whose links survive a renamed mount; it is not listed.
//!
//! Sign-in: HTTP Basic with the person's username and one of their desktop / WebDAV passwords
//! (settings; `/api/account/dav-passwords`), never their osada password: a program keeps the
//! password, and one taken out of it is removed in settings without changing anything else. The
//! desktop app makes its own when it is paired. The same password reaches `/api/desktop/…`, the
//! little the desktop app asks besides WebDAV: who has a file open, the places.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use axum::{
    body::{to_bytes, Body},
    extract::{Path, Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, delete, get},
    Json, Router,
};
use base64::Engine as _;
use futures_util::TryStreamExt;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_util::io::ReaderStream;

use crate::osada1::{
    auth::User,
    crypto,
    db::now,
    edge::{self, Remote},
    edits,
    error::{AppError, Res},
    files::{self, Target},
    http_util, locks, quota,
    vfs::{valid_name, ByteStream, Entry, FsError, RelPath},
    App,
};

/// Where the files are.
pub const ROOT: &str = "/dav";
/// The folder of what others shared with the person.
const SHARED: &str = "Shared with me";
/// A request body (PROPFIND, PROPPATCH, LOCK) bigger than this is refused.
const BODY_MAX: usize = 1 << 20;
/// A copy of a folder stops at this many entries.
const COPY_MAX: usize = 100_000;
/// Desktop / WebDAV passwords start with this.
const PW_PREFIX: &str = "osd-";
/// Passwords a person may have.
const PW_MAX: i64 = 50;

const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/dav", any(dav))
        .route("/dav/", any(dav))
        .route("/dav/{*path}", any(dav))
        .route("/api/desktop/me", get(desktop_me))
        .route("/api/desktop/who/{loc}", get(desktop_who))
        .route("/api/desktop/who/{loc}/{*path}", get(desktop_who))
        .route("/api/account/dav-passwords", get(list_pw).post(create_pw))
        .route("/api/account/dav-passwords/{id}", delete(remove_pw))
}

/* ---- signing in ---- */

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Basic realm=\"osada\", charset=\"UTF-8\""), (header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "your username and a desktop / WebDAV password of yours (osada: settings, desktop app and WebDAV)\n",
    )
        .into_response()
}

fn basic(h: &HeaderMap) -> Option<(String, String)> {
    let v = h.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, b) = v.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let raw = base64::engine::general_purpose::STANDARD.decode(b.trim()).ok()?;
    let s = String::from_utf8(raw).ok()?;
    let (u, p) = s.split_once(':')?;
    Some((u.trim().to_string(), p.trim().to_string()))
}

/// The person a request's Basic credentials are, or the 401 (403 from an address the account may
/// not be used from).
fn signed_in(app: &App, h: &HeaderMap, remote: Option<IpAddr>) -> Result<User, Response> {
    let Some((name, pw)) = basic(h) else { return Err(unauthorized()) };
    if !pw.starts_with(PW_PREFIX) {
        return Err(unauthorized());
    }
    let hash = crypto::sha256_hex(&pw);
    let t = now();
    let found = app.db.opt(|c| {
        let (user, last, id): (User, Option<i64>, i64) = c.query_row(
            "SELECT u.id, u.username, u.is_admin, u.remote_cidrs, p.last_used, p.id
             FROM dav_passwords p JOIN users u ON u.id = p.user_id WHERE p.token_hash = ?1 AND u.disabled = 0",
            [&hash],
            |r| Ok((User { id: r.get(0)?, username: r.get(1)?, admin: r.get(2)?, cidrs: r.get(3)? }, r.get(4)?, r.get(5)?)),
        )?;
        if last.is_none_or(|l| t - l > 60) {
            c.execute("UPDATE dav_passwords SET last_used = ?1 WHERE id = ?2", params![t, id])?;
        }
        Ok(user)
    });
    let user = match found {
        Ok(Some(u)) => u,
        _ => {
            tracing::info!("dav: a wrong password for {name:?}");
            return Err(unauthorized());
        }
    };
    // the username as signed in with, or its part before @ (a UPN)
    let given = name.split('@').next().unwrap_or("");
    if !name.eq_ignore_ascii_case(&user.username) && !given.eq_ignore_ascii_case(&user.username) {
        tracing::info!("dav: {name:?} with a password of {}", user.username);
        return Err(unauthorized());
    }
    if let Some(ip) = remote {
        if !edge::allowed(app, &user.cidrs, ip) {
            return Err(plain(StatusCode::FORBIDDEN, &format!("{} cannot be used from {ip}", user.username)));
        }
    }
    Ok(user)
}

/// The person of a request with Basic credentials (auth.rs: the office of the desktop program).
pub fn person(app: &App, h: &HeaderMap, remote: Option<IpAddr>) -> Option<User> {
    signed_in(app, h, remote).ok()
}

fn plain(status: StatusCode, msg: &str) -> Response {
    (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], format!("{msg}\n")).into_response()
}

/* ---- where a request is ---- */

/// The person's places: (name, loc; None for the shared folder) at the top, and what is shared with
/// them (name, loc).
struct Places {
    top: Vec<(String, Option<String>)>,
    shared: Vec<(String, String)>,
}

/// A name that can be a path segment.
fn seg_name(s: &str) -> String {
    let n: String = s.trim().replace(['/', '\0'], "-");
    if valid_name(&n) {
        n
    } else {
        "_".into()
    }
}

/// Names made unique (case aside): "x", "x (2)", …
fn unique<T>(v: &mut [(String, T)]) {
    let mut seen = HashSet::new();
    for (n, _) in v.iter_mut() {
        let base = n.clone();
        let mut k = 1;
        while !seen.insert(n.to_lowercase()) {
            k += 1;
            *n = format!("{base} ({k})");
        }
    }
}

fn places(app: &App, user: &User) -> Res<Places> {
    let mut top: Vec<(String, Option<String>)> = vec![("Home".into(), Some("home".into()))];
    let sub_of: Option<String> = app.db.opt(|c| c.query_row("SELECT sub FROM users WHERE id = ?1", [user.id], |r| r.get(0)))?.flatten();
    if let (Some(b), Some(s)) = (&app.bridge, sub_of) {
        let mut g = b.groups_of(&s);
        g.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        for (gid, name) in g {
            top.push((seg_name(&name), Some(format!("g{gid}"))));
        }
    }
    let mounts: Vec<(i64, String)> = app.db.with(|c| {
        let mut st = c.prepare("SELECT id, name FROM mounts WHERE user_id = ?1 ORDER BY name COLLATE NOCASE")?;
        let v = st.query_map([user.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>();
        v
    })?;
    for (id, name) in mounts {
        top.push((seg_name(&name), Some(format!("m{id}"))));
    }
    top.push((SHARED.into(), None));
    unique(&mut top);
    let mut shared: Vec<(String, String)> = app.db.with(|c| {
        let mut out = Vec::new();
        let mut st = c.prepare(
            "SELECT s.id, s.path FROM shares s JOIN users o ON o.id = s.owner_id WHERE s.recipient_id = ?1 AND o.disabled = 0 ORDER BY s.created",
        )?;
        for r in st.query_map([user.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, p) = r?;
            out.push((seg_name(p.rsplit('/').next().unwrap_or("shared")), format!("s{id}")));
        }
        let mut st = c.prepare("SELECT s.id, s.path FROM group_shares s WHERE s.recipient_id = ?1 AND (s.by_id IS NULL OR s.by_id NOT IN (SELECT id FROM users WHERE disabled = 1)) ORDER BY s.created")?;
        for r in st.query_map([user.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, p) = r?;
            out.push((seg_name(p.rsplit('/').next().unwrap_or("shared")), format!("s-{id}")));
        }
        Ok(out)
    })?;
    unique(&mut shared);
    Ok(Places { top, shared })
}

fn enc(s: &str) -> String {
    utf8_percent_encode(s, SEGMENT).to_string()
}

/// The decoded segments of a path under /dav.
fn segments(path: &str) -> Res<Vec<String>> {
    let rest = path.strip_prefix(ROOT).ok_or_else(AppError::not_found)?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return Err(AppError::not_found());
    }
    let mut v = Vec::new();
    for s in rest.split('/').filter(|s| !s.is_empty()) {
        let d = percent_decode_str(s).decode_utf8().map_err(|_| AppError::bad("a name that is not UTF-8"))?.into_owned();
        if !valid_name(&d) {
            return Err(AppError::bad(format!("bad name {d:?}")));
        }
        v.push(d);
    }
    Ok(v)
}

/// A place's file or folder.
struct Spot {
    t: Target,
    /// the href of the place's root (or the shared item), without a slash at the end
    base: String,
}

enum At {
    /// /dav/
    Root,
    /// /dav/Shared with me/
    Shared(String),
    In(Spot),
}

impl Spot {
    fn href(&self, p: &RelPath, dir: bool) -> String {
        let rel = p.strip_prefix(&self.t.root).unwrap_or_default();
        let mut s = self.base.clone();
        s.push_str(&http_util::encode_path(&rel));
        if dir {
            s.push('/');
        }
        s
    }
    fn store(&self) -> String {
        files::store_of(&self.t)
    }
    fn key(&self) -> String {
        self.t.path.to_string()
    }
    /// The place itself (its root, or the shared item): not deleted, moved, locked.
    fn is_top(&self) -> bool {
        self.t.path == self.t.root
    }
    fn item(&self, p: &RelPath, e: &Entry) -> Item {
        Item {
            href: self.href(p, e.is_dir),
            name: self.t.name(p),
            dir: e.is_dir,
            size: e.size,
            mtime: Some(e.mtime),
            etag: Some(e.etag()),
            key: Some((self.store(), p.to_string())),
            write: self.t.write,
            quota: None,
        }
    }
}

async fn locate(app: &App, user: &User, segs: &[String]) -> Res<At> {
    let Some(first) = segs.first() else { return Ok(At::Root) };
    let (loc, n) = if let Some(loc) = first.strip_prefix('~') {
        (loc.to_string(), 1)
    } else {
        let pl = places(app, user)?;
        match pl.top.iter().find(|(n, _)| n == first) {
            Some((_, Some(loc))) => (loc.clone(), 1),
            Some((name, None)) => {
                let Some(second) = segs.get(1) else { return Ok(At::Shared(name.clone())) };
                let (_, loc) = pl.shared.iter().find(|(n, _)| n == second).ok_or_else(AppError::not_found)?;
                (loc.clone(), 2)
            }
            None => return Err(AppError::not_found()),
        }
    };
    let sub = segs[n..].join("/");
    let t = files::resolve(app, user, &loc, &sub).await?;
    let base = format!("{ROOT}/{}", segs[..n].iter().map(|s| enc(s)).collect::<Vec<_>>().join("/"));
    Ok(At::In(Spot { t, base }))
}

/* ---- the requests ---- */

async fn dav(State(app): State<Arc<App>>, req: Request) -> Response {
    let remote = req.extensions().get::<Remote>().map(|r| r.0);
    if req.method() == Method::OPTIONS && !req.headers().contains_key(header::AUTHORIZATION) {
        // what this is, before signing in (Windows asks so)
        return options();
    }
    let user = match signed_in(&app, req.headers(), remote) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match serve(&app, &user, req).await {
        Ok(r) => r,
        Err(e) => plain(e.status, &e.msg),
    }
}

fn options() -> Response {
    (
        StatusCode::OK,
        [
            ("dav", "1, 2"),
            ("allow", "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, MKCOL, COPY, MOVE, LOCK, UNLOCK"),
            ("ms-author-via", "DAV"),
        ],
    )
        .into_response()
}

async fn serve(app: &Arc<App>, user: &User, req: Request) -> Res<Response> {
    let (parts, body) = req.into_parts();
    let h = &parts.headers;
    let m = parts.method.as_str().to_ascii_uppercase();
    if m == "OPTIONS" {
        return Ok(options());
    }
    let segs = segments(parts.uri.path())?;
    let at = locate(app, user, &segs).await?;
    match m.as_str() {
        "PROPFIND" => propfind(app, user, &at, h, body).await,
        "GET" | "HEAD" => get_(app, user, &at, h).await,
        "PUT" => put(app, user, &at, h, body).await,
        "DELETE" => remove(app, user, &at, h).await,
        "MKCOL" => mkcol(app, user, &at, h, body).await,
        "COPY" | "MOVE" => copy_move(app, user, &at, h, m == "MOVE").await,
        "PROPPATCH" => proppatch(user, &at, h, body).await,
        "LOCK" => lock(app, user, &at, h, body).await,
        "UNLOCK" => unlock(user, &at, h).await,
        _ => Err(AppError::new(StatusCode::METHOD_NOT_ALLOWED, "not a method of WebDAV here")),
    }
}

fn tokens(h: &HeaderMap) -> Vec<String> {
    locks::tokens(h.get("if").and_then(|v| v.to_str().ok()))
}

async fn body_text(body: Body) -> Res<String> {
    let b = to_bytes(body, BODY_MAX).await.map_err(|_| AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "the request's XML is too big"))?;
    String::from_utf8(b.to_vec()).map_err(|_| AppError::bad("the request's XML is not UTF-8"))
}

fn xml_response(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/xml; charset=utf-8")], body).into_response()
}

/// 423: what is in the way (`no-conflicting-lock` for a LOCK, else `lock-token-submitted`).
fn locked(href: &str, lock: bool) -> Response {
    let what = if lock { "no-conflicting-lock" } else { "lock-token-submitted" };
    xml_response(
        StatusCode::LOCKED,
        format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:error xmlns:D=\"DAV:\"><D:{what}><D:href>{}</D:href></D:{what}></D:error>", esc(href)),
    )
}

fn depth(h: &HeaderMap) -> Option<&str> {
    h.get("depth").and_then(|v| v.to_str().ok()).map(str::trim)
}

/* ---- PROPFIND ---- */

struct Item {
    href: String,
    name: String,
    dir: bool,
    size: u64,
    mtime: Option<i64>,
    etag: Option<String>,
    /// (store, path): where its locks are
    key: Option<(String, String)>,
    write: bool,
    /// (used, available) bytes
    quota: Option<(u64, u64)>,
}

impl Item {
    fn folder(href: String, name: &str) -> Item {
        Item { href, name: name.into(), dir: true, size: 0, mtime: None, etag: None, key: None, write: false, quota: None }
    }
}

enum Want {
    All,
    Names,
    Props(Vec<(String, String)>),
}

fn want_of(body: &str) -> Res<Want> {
    if body.trim().is_empty() {
        return Ok(Want::All);
    }
    let doc = xml::parse(body).ok_or_else(|| AppError::bad("not XML"))?;
    if !doc.is("DAV:", "propfind") {
        return Err(AppError::bad("not a propfind"));
    }
    for k in &doc.kids {
        if k.is("DAV:", "allprop") {
            return Ok(Want::All);
        }
        if k.is("DAV:", "propname") {
            return Ok(Want::Names);
        }
        if k.is("DAV:", "prop") {
            // each comes back for each file in the folder
            if k.kids.len() > 200 || k.kids.iter().map(|p| p.ns.len() + p.name.len()).sum::<usize>() > 8192 {
                return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too many properties asked for at once"));
            }
            return Ok(Want::Props(k.kids.iter().map(|p| (p.ns.clone(), p.name.clone())).collect()));
        }
    }
    Ok(Want::All)
}

const LIVE: [&str; 11] = [
    "resourcetype",
    "displayname",
    "getlastmodified",
    "creationdate",
    "getetag",
    "getcontentlength",
    "getcontenttype",
    "supportedlock",
    "lockdiscovery",
    "quota-used-bytes",
    "quota-available-bytes",
];

const SUPPORTED: &str = "<D:supportedlock><D:lockentry><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype></D:lockentry><D:lockentry><D:lockscope><D:shared/></D:lockscope><D:locktype><D:write/></D:locktype></D:lockentry></D:supportedlock>";

fn http_date(t: i64) -> String {
    httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_secs(t.max(0) as u64))
}

fn mime_of(name: &str) -> String {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    mime_guess::from_ext(&ext).first_or_octet_stream().essence_str().to_string()
}

/// `2026-12-05T10:00:00Z`
fn rfc3339(t: i64) -> String {
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => o.push(c),
        }
    }
    o
}

/// An element named as a client asked for it (a property osada does not have), or None when the
/// name could not be one.
fn empty_el(ns: &str, name: &str) -> Option<String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) || name.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
        return None;
    }
    Some(if ns == "DAV:" {
        format!("<D:{name}/>")
    } else if ns.is_empty() {
        format!("<{name} xmlns=\"\"/>")
    } else {
        format!("<x:{name} xmlns:x=\"{}\"/>", esc(ns))
    })
}

fn activelock(exclusive: bool, deep: bool, owner: &str, owner_href: bool, secs: u64, token: Option<&str>, root: &str) -> String {
    let owner = if owner.is_empty() {
        String::new()
    } else if owner_href {
        format!("<D:owner><D:href>{}</D:href></D:owner>", esc(owner))
    } else {
        format!("<D:owner>{}</D:owner>", esc(owner))
    };
    let token = token.map(|t| format!("<D:locktoken><D:href>{}</D:href></D:locktoken>", esc(t))).unwrap_or_default();
    format!(
        "<D:activelock><D:locktype><D:write/></D:locktype><D:lockscope><D:{}/></D:lockscope><D:depth>{}</D:depth>{owner}<D:timeout>Second-{secs}</D:timeout>{token}<D:lockroot><D:href>{}</D:href></D:lockroot></D:activelock>",
        if exclusive { "exclusive" } else { "shared" },
        if deep { "infinity" } else { "0" },
        esc(root)
    )
}

fn lock_of(l: &locks::Lock, root: &str) -> String {
    activelock(l.exclusive, l.deep, &l.owner, l.owner_href, l.left().max(1), Some(&l.token), root)
}

/// The locks on an item; when there are none, the others editing it in osada's pages, as locks
/// without a token (a program that asks shows who has it).
fn lockdiscovery(it: &Item, user: &User) -> String {
    let mut x = String::from("<D:lockdiscovery>");
    if let Some((store, path)) = &it.key {
        let ls = locks::blocking(store, path, false);
        for l in &ls {
            x.push_str(&lock_of(l, &it.href));
        }
        if ls.is_empty() && !it.dir {
            for (uid, name, _, view) in edits::open_now(store, path) {
                if uid != user.id && !view {
                    x.push_str(&activelock(true, false, &format!("{name} (osada in the browser)"), false, 180, None, &it.href));
                }
            }
        }
    }
    x.push_str("</D:lockdiscovery>");
    x
}

fn live(it: &Item, n: &str, user: &User) -> Option<String> {
    match n {
        "resourcetype" => Some(if it.dir { "<D:resourcetype><D:collection/></D:resourcetype>" } else { "<D:resourcetype/>" }.into()),
        "displayname" => Some(format!("<D:displayname>{}</D:displayname>", esc(&it.name))),
        "getlastmodified" => it.mtime.map(|t| format!("<D:getlastmodified>{}</D:getlastmodified>", http_date(t))),
        "creationdate" => it.mtime.map(|t| format!("<D:creationdate>{}</D:creationdate>", rfc3339(t))),
        "getetag" => it.etag.as_ref().map(|e| format!("<D:getetag>{}</D:getetag>", esc(e))),
        "getcontentlength" if !it.dir => Some(format!("<D:getcontentlength>{}</D:getcontentlength>", it.size)),
        "getcontenttype" if !it.dir => Some(format!("<D:getcontenttype>{}</D:getcontenttype>", esc(&mime_of(&it.name)))),
        "supportedlock" if it.key.is_some() && it.write => Some(SUPPORTED.into()),
        "lockdiscovery" if it.key.is_some() => Some(lockdiscovery(it, user)),
        "quota-used-bytes" => it.quota.map(|(u, _)| format!("<D:quota-used-bytes>{u}</D:quota-used-bytes>")),
        "quota-available-bytes" => it.quota.map(|(_, a)| format!("<D:quota-available-bytes>{a}</D:quota-available-bytes>")),
        _ => None,
    }
}

fn response_xml(x: &mut String, it: &Item, want: &Want, user: &User) {
    let mut ok = String::new();
    let mut missing = String::new();
    match want {
        Want::Names => {
            for n in LIVE {
                if live(it, n, user).is_some() {
                    ok.push_str(&format!("<D:{n}/>"));
                }
            }
        }
        Want::All => {
            for n in &LIVE[..9] {
                if let Some(v) = live(it, n, user) {
                    ok.push_str(&v);
                }
            }
        }
        Want::Props(list) => {
            for (ns, n) in list {
                match (ns == "DAV:").then(|| live(it, n, user)).flatten() {
                    Some(v) => ok.push_str(&v),
                    None => missing.push_str(&empty_el(ns, n).unwrap_or_default()),
                }
            }
        }
    }
    x.push_str("<D:response><D:href>");
    x.push_str(&esc(&it.href));
    x.push_str("</D:href>");
    if !ok.is_empty() || missing.is_empty() {
        x.push_str(&format!("<D:propstat><D:prop>{ok}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>"));
    }
    if !missing.is_empty() {
        x.push_str(&format!("<D:propstat><D:prop>{missing}</D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat>"));
    }
    x.push_str("</D:response>");
}

fn multistatus(items: &[Item], want: &Want, user: &User) -> Response {
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\">");
    for it in items {
        response_xml(&mut x, it, want, user);
    }
    x.push_str("</D:multistatus>");
    xml_response(StatusCode::MULTI_STATUS, x)
}

/// The top folder's entries.
fn top_items(pl: &Places) -> Vec<Item> {
    pl.top.iter().map(|(n, _)| Item::folder(format!("{ROOT}/{}/", enc(n)), n)).collect()
}

/// What is shared with the person, each with its file's or folder's own details.
async fn shared_items(app: &App, user: &User, pl: &Places, folder: &str) -> Vec<Item> {
    let mut out = Vec::new();
    for (name, loc) in &pl.shared {
        let Ok(t) = files::resolve(app, user, loc, "").await else { continue };
        let Ok(e) = t.backend.stat(&t.path).await else { continue };
        let spot = Spot { base: format!("{ROOT}/{}/{}", enc(folder), enc(name)), t };
        let mut it = spot.item(&spot.t.path, &e);
        it.name = name.clone();
        out.push(it);
    }
    out
}

async fn quota_of(app: &Arc<App>, user: &User, t: &Target) -> Option<(u64, u64)> {
    if t.mount.is_none() && t.group.is_none() && t.owner == user.id {
        if let Ok(Some(limit)) = quota::limit(app, user.id) {
            let used = app.quotas.used(app, user.id).await.ok()?;
            return Some((used, limit.saturating_sub(used)));
        }
    }
    t.backend.space(&t.root).await.ok().flatten().map(|s| (s.used, s.free))
}

async fn propfind(app: &Arc<App>, user: &User, at: &At, h: &HeaderMap, body: Body) -> Res<Response> {
    let want = want_of(&body_text(body).await?)?;
    let one = match depth(h) {
        Some("0") => false,
        Some("1") | None => true,
        _ => {
            return Ok(xml_response(
                StatusCode::FORBIDDEN,
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:error xmlns:D=\"DAV:\"><D:propfind-finite-depth/></D:error>".into(),
            ))
        }
    };
    let mut items = Vec::new();
    match at {
        At::Root => {
            items.push(Item::folder(format!("{ROOT}/"), "osada"));
            if one {
                items.extend(top_items(&places(app, user)?));
            }
        }
        At::Shared(name) => {
            items.push(Item::folder(format!("{ROOT}/{}/", enc(name)), name));
            if one {
                items.extend(shared_items(app, user, &places(app, user)?, name).await);
            }
        }
        At::In(s) => {
            let e = s.t.backend.stat(&s.t.path).await?;
            let mut it = s.item(&s.t.path, &e);
            if e.is_dir && matches!(&want, Want::Props(l) if l.iter().any(|(ns, n)| ns == "DAV:" && n.starts_with("quota-"))) {
                it.quota = quota_of(app, user, &s.t).await;
            }
            items.push(it);
            if one && e.is_dir {
                let mut list = s.t.backend.list(&s.t.path).await?;
                list.sort_by(|a, b| a.name.cmp(&b.name));
                for c in list {
                    let Ok(p) = s.t.path.child(&c.name) else { continue };
                    items.push(s.item(&p, &c));
                }
            }
        }
    }
    Ok(multistatus(&items, &want, user))
}

/* ---- GET, HEAD ---- */

fn listing(title: &str, items: &[Item]) -> Response {
    let mut x = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{0}</title><style>body{{font:14px sans-serif;margin:2em}}li{{margin:.2em 0}}</style><h1>{0}</h1><p>WebDAV: open this address in a file manager (<code>davs://</code>) or a program.</p><ul>",
        esc(title)
    );
    for it in items {
        x.push_str(&format!("<li><a href=\"{}\">{}{}</a></li>", esc(&it.href), esc(&it.name), if it.dir { "/" } else { "" }));
    }
    x.push_str("</ul>");
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'")], x)
        .into_response()
}

async fn get_(app: &Arc<App>, user: &User, at: &At, h: &HeaderMap) -> Res<Response> {
    match at {
        At::Root => Ok(listing("osada", &top_items(&places(app, user)?))),
        At::Shared(name) => Ok(listing(name, &shared_items(app, user, &places(app, user)?, name).await)),
        At::In(s) => {
            let e = s.t.backend.stat(&s.t.path).await?;
            if e.is_dir {
                let mut list = s.t.backend.list(&s.t.path).await?;
                list.sort_by(|a, b| (!a.is_dir, a.name.to_lowercase()).cmp(&(!b.is_dir, b.name.to_lowercase())));
                let items: Vec<Item> = list.iter().filter_map(|c| s.t.path.child(&c.name).ok().map(|p| s.item(&p, c))).collect();
                return Ok(listing(&s.t.name(&s.t.path), &items));
            }
            let (e, r) = s.t.backend.open(&s.t.path).await?;
            files::note(3, "read", &user.username, s.t.owner, s.t.mount, s.t.group.as_deref(), &s.t.path, None, Some(e.size), "dav");
            Ok(http_util::serve(e, r, h, &s.t.name(&s.t.path), false, false, None).await)
        }
    }
}

/* ---- changes ---- */

fn spot<'a>(at: &'a At, what: &str) -> Res<&'a Spot> {
    match at {
        At::In(s) => Ok(s),
        _ => Err(AppError::new(StatusCode::FORBIDDEN, format!("osada's top folders cannot be {what}"))),
    }
}

fn writable(s: &Spot) -> Res<()> {
    if !s.t.write {
        return Err(AppError::new(StatusCode::FORBIDDEN, "read only: shared with you to look at"));
    }
    Ok(())
}

async fn parent_is_folder(s: &Spot) -> Res<()> {
    let Some(parent) = s.t.path.parent() else { return Err(AppError::new(StatusCode::CONFLICT, "no folder above it")) };
    if !parent.starts_with(&s.t.root) {
        return Err(AppError::new(StatusCode::CONFLICT, "no folder above it"));
    }
    match s.t.backend.stat(&parent).await {
        Ok(e) if e.is_dir => Ok(()),
        Ok(_) | Err(FsError::NotFound) => Err(AppError::new(StatusCode::CONFLICT, "the folder above it is not there")),
        Err(e) => Err(e.into()),
    }
}

fn header_str<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok()).map(str::trim)
}

async fn put(app: &Arc<App>, user: &User, at: &At, h: &HeaderMap, body: Body) -> Res<Response> {
    let s = spot(at, "written")?;
    writable(s)?;
    if h.contains_key(header::CONTENT_RANGE) {
        return Err(AppError::bad("a part of a file cannot be put (Content-Range)"));
    }
    let _one = files::one_writer(format!("{}\u{1}{}", s.store(), s.t.path)).await;
    let cur = match s.t.backend.stat(&s.t.path).await {
        Ok(e) => Some(e),
        Err(FsError::NotFound) => None,
        Err(e) => return Err(e.into()),
    };
    if cur.as_ref().is_some_and(|e| e.is_dir) {
        return Err(AppError::new(StatusCode::METHOD_NOT_ALLOWED, "a folder"));
    }
    if cur.is_none() {
        parent_is_folder(s).await?;
    }
    if locks::may_change(&s.store(), &s.key(), false, user.id, &tokens(h)).is_err() {
        return Ok(locked(&s.href(&s.t.path, false), false));
    }
    if let Some(want) = header_str(h, "if-match") {
        if !cur.as_ref().is_some_and(|e| want == "*" || want.split(',').any(|w| w.trim() == e.etag())) {
            return Err(AppError::new(StatusCode::PRECONDITION_FAILED, "the file changed or is gone (If-Match)"));
        }
    }
    if header_str(h, "if-none-match") == Some("*") && cur.is_some() {
        return Err(AppError::new(StatusCode::PRECONDITION_FAILED, "the file exists already (If-None-Match: *)"));
    }
    let w = quota::start_for(app, &s.t, cur.as_ref().map_or(0, |e| e.size), quota::length(h)).await?;
    let mut data: ByteStream = Box::pin(body.into_data_stream().map_err(std::io::Error::other));
    if let Some(w) = &w {
        data = w.wrap(data);
    }
    let e = s.t.backend.write(&s.t.path, data).await.map_err(|e| quota::why(&w, e))?;
    if let Some(w) = w {
        w.stored();
    }
    app.sizes.touch(&files::store_id(s.t.owner, s.t.mount), &s.t.path);
    files::note(1, if cur.is_some() { "write" } else { "create" }, &user.username, s.t.owner, s.t.mount, s.t.group.as_deref(), &s.t.path, None, Some(e.size), "dav");
    edits::changed(&s.store(), &s.key(), &e.etag(), user, None);
    let status = if cur.is_some() { StatusCode::NO_CONTENT } else { StatusCode::CREATED };
    Ok((status, [(header::ETAG, e.etag())]).into_response())
}

async fn remove(app: &Arc<App>, user: &User, at: &At, h: &HeaderMap) -> Res<Response> {
    let s = spot(at, "deleted")?;
    if s.is_top() {
        return Err(AppError::new(StatusCode::FORBIDDEN, "a place itself cannot be deleted"));
    }
    writable(s)?;
    let e = s.t.backend.stat(&s.t.path).await?;
    if locks::may_change(&s.store(), &s.key(), true, user.id, &tokens(h)).is_err() {
        return Ok(locked(&s.href(&s.t.path, e.is_dir), false));
    }
    files::remove_item(app, &s.t, &s.t.path).await?;
    files::changed(app, &s.t);
    locks::forget(&s.store(), &s.key());
    files::note(1, "delete", &user.username, s.t.owner, s.t.mount, s.t.group.as_deref(), &s.t.path, None, None, "dav");
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn mkcol(app: &Arc<App>, user: &User, at: &At, h: &HeaderMap, body: Body) -> Res<Response> {
    let s = match at {
        At::In(s) => s,
        _ => return Err(AppError::new(StatusCode::METHOD_NOT_ALLOWED, "there already")),
    };
    if !body_text(body).await?.is_empty() {
        return Err(AppError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "a folder is made without a body"));
    }
    match s.t.backend.stat(&s.t.path).await {
        Ok(_) => return Err(AppError::new(StatusCode::METHOD_NOT_ALLOWED, "there already")),
        Err(FsError::NotFound) => {}
        Err(e) => return Err(e.into()),
    }
    writable(s)?;
    parent_is_folder(s).await?;
    if locks::may_change(&s.store(), &s.key(), false, user.id, &tokens(h)).is_err() {
        return Ok(locked(&s.href(&s.t.path, true), false));
    }
    s.t.backend.mkdir(&s.t.path).await?;
    app.sizes.touch(&files::store_id(s.t.owner, s.t.mount), &s.t.path);
    files::note(1, "mkdir", &user.username, s.t.owner, s.t.mount, s.t.group.as_deref(), &s.t.path, None, None, "dav");
    Ok(StatusCode::CREATED.into_response())
}

/// `Destination`'s path (an absolute URL or a path).
fn destination(h: &HeaderMap) -> Res<Vec<String>> {
    let d = header_str(h, "destination").ok_or_else(|| AppError::bad("no Destination"))?;
    let path = match d.find("://") {
        Some(i) => d[i + 3..].find('/').map_or("/", |j| &d[i + 3 + j..]),
        None => d,
    };
    let path = path.split(['?', '#']).next().unwrap_or("");
    segments(path).map_err(|_| AppError::new(StatusCode::BAD_GATEWAY, "the destination is not in osada's /dav/"))
}

/// A file or folder (with `deep`, everything in it) from one place to another, as a copy.
async fn copy_tree(app: &Arc<App>, from: &Target, src: &RelPath, to: &Target, dst: &RelPath, deep: bool) -> Res<()> {
    let first = from.backend.stat(src).await?;
    let mut todo = vec![(src.clone(), dst.clone(), first.is_dir, 0u32)];
    let mut n = 0;
    while let Some((s, d, dir, level)) = todo.pop() {
        n += 1;
        if n > COPY_MAX {
            return Err(AppError::bad(format!("more than {COPY_MAX} files and folders; copy them in parts")));
        }
        if dir {
            match to.backend.mkdir(&d).await {
                Ok(()) | Err(FsError::Exists) => {}
                Err(e) => return Err(e.into()),
            }
            // Depth: 0 copies the folder alone
            if deep && level < 32 {
                for c in from.backend.list(&s).await? {
                    todo.push((s.child(&c.name)?, d.child(&c.name)?, c.is_dir, level + 1));
                }
            }
        } else {
            let (e, r) = from.backend.open(&s).await?;
            let w = quota::start_for(app, &to, 0, Some(e.size)).await?;
            let mut data: ByteStream = Box::pin(ReaderStream::new(r));
            if let Some(w) = &w {
                data = w.wrap(data);
            }
            to.backend.write(&d, data).await.map_err(|x| quota::why(&w, x))?;
            if let Some(w) = w {
                w.stored();
            }
            let _ = to.backend.set_mtime(&d, e.mtime).await;
        }
    }
    Ok(())
}

async fn copy_move(app: &Arc<App>, user: &User, at: &At, h: &HeaderMap, moving: bool) -> Res<Response> {
    let s = spot(at, if moving { "moved" } else { "copied" })?;
    if moving && s.is_top() {
        return Err(AppError::new(StatusCode::FORBIDDEN, "a place itself cannot be moved"));
    }
    if moving {
        writable(s)?;
    }
    let e = s.t.backend.stat(&s.t.path).await?;
    let dsegs = destination(h)?;
    let At::In(d) = locate(app, user, &dsegs).await? else { return Err(AppError::new(StatusCode::FORBIDDEN, "not into osada's top folders")) };
    if d.is_top() {
        return Err(AppError::new(StatusCode::FORBIDDEN, "not over a place itself"));
    }
    writable(&d)?;
    let same = s.store() == d.store();
    if same && (d.t.path == s.t.path || d.t.path.starts_with(&s.t.path)) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "not onto itself or into itself"));
    }
    // (its folder taken away first, it would be gone before it is moved; Round 66)
    if same && s.t.path.starts_with(&d.t.path) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "not over the folder it is in"));
    }
    let overwrite = !matches!(header_str(h, "overwrite"), Some("F" | "f"));
    let deep = !matches!(depth(h), Some("0")) || moving;
    let toks = tokens(h);
    if moving && locks::may_change(&s.store(), &s.key(), true, user.id, &toks).is_err() {
        return Ok(locked(&s.href(&s.t.path, e.is_dir), false));
    }
    if locks::may_change(&d.store(), &d.key(), true, user.id, &toks).is_err() {
        return Ok(locked(&d.href(&d.t.path, e.is_dir), false));
    }
    let there = match d.t.backend.stat(&d.t.path).await {
        Ok(_) => true,
        Err(FsError::NotFound) => false,
        Err(e) => return Err(e.into()),
    };
    if there && !overwrite {
        return Err(AppError::new(StatusCode::PRECONDITION_FAILED, "there is something there already (Overwrite: F)"));
    }
    if !there {
        parent_is_folder(&d).await?;
    }
    if there {
        files::remove_item(app, &d.t, &d.t.path).await?;
        locks::forget(&d.store(), &d.key());
    }
    if moving && same {
        files::move_item(app, &s.t, &s.t.path, &d.t.path).await?;
    } else {
        copy_tree(app, &s.t, &s.t.path, &d.t, &d.t.path, deep).await?;
        if moving {
            files::remove_item(app, &s.t, &s.t.path).await?;
        }
    }
    if moving {
        locks::forget(&s.store(), &s.key());
        files::changed(app, &s.t);
    }
    app.sizes.touch(&files::store_id(d.t.owner, d.t.mount), &d.t.path);
    files::changed(app, &d.t);
    let op = if moving { "move" } else { "copy" };
    files::note(1, op, &user.username, s.t.owner, s.t.mount, s.t.group.as_deref(), &s.t.path, Some(&d.t.path), None, "dav");
    Ok(if there { StatusCode::NO_CONTENT } else { StatusCode::CREATED }.into_response())
}

/// Properties set or removed: taken (Windows and macOS set theirs and give up when refused), kept
/// nowhere; a modification time set this way is set on the file.
async fn proppatch(user: &User, at: &At, h: &HeaderMap, body: Body) -> Res<Response> {
    let s = spot(at, "changed")?;
    writable(s)?;
    let e = s.t.backend.stat(&s.t.path).await?;
    let href = s.href(&s.t.path, e.is_dir);
    if locks::may_change(&s.store(), &s.key(), false, user.id, &tokens(h)).is_err() {
        return Ok(locked(&href, false));
    }
    let doc = xml::parse(&body_text(body).await?).ok_or_else(|| AppError::bad("not XML"))?;
    if !doc.is("DAV:", "propertyupdate") {
        return Err(AppError::bad("not a propertyupdate"));
    }
    let mut props = String::new();
    for op in &doc.kids {
        for prop in op.kids.iter().filter(|p| p.is("DAV:", "prop")) {
            for p in &prop.kids {
                if op.is("DAV:", "set") && (p.name == "Win32LastModifiedTime" || p.is("DAV:", "getlastmodified")) {
                    if let Ok(t) = httpdate::parse_http_date(p.all_text().trim()) {
                        if let Ok(d) = t.duration_since(UNIX_EPOCH) {
                            let _ = s.t.backend.set_mtime(&s.t.path, d.as_secs() as i64).await;
                        }
                    }
                }
                props.push_str(&empty_el(&p.ns, &p.name).unwrap_or_default());
            }
        }
    }
    Ok(xml_response(
        StatusCode::MULTI_STATUS,
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\"><D:response><D:href>{}</D:href><D:propstat><D:prop>{props}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>",
            esc(&href)
        ),
    ))
}

/* ---- LOCK, UNLOCK ---- */

fn lock_answer(status: StatusCode, l: &locks::Lock, href: &str) -> Response {
    let body = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:prop xmlns:D=\"DAV:\"><D:lockdiscovery>{}</D:lockdiscovery></D:prop>", lock_of(l, href));
    (status, [(header::CONTENT_TYPE, "application/xml; charset=utf-8".to_string()), (header::HeaderName::from_static("lock-token"), format!("<{}>", l.token))], body).into_response()
}

async fn lock(app: &Arc<App>, user: &User, at: &At, h: &HeaderMap, body: Body) -> Res<Response> {
    let s = spot(at, "locked")?;
    if s.is_top() && s.t.root.is_root() {
        return Err(AppError::new(StatusCode::FORBIDDEN, "a place itself cannot be locked"));
    }
    writable(s)?;
    let secs = locks::timeout(header_str(h, "timeout"));
    let text = body_text(body).await?;
    let cur = match s.t.backend.stat(&s.t.path).await {
        Ok(e) => Some(e),
        Err(FsError::NotFound) => None,
        Err(e) => return Err(e.into()),
    };
    let dir = cur.as_ref().is_some_and(|e| e.is_dir);
    let href = s.href(&s.t.path, dir);
    if text.trim().is_empty() {
        // a refresh: the lock named in If
        for t in tokens(h) {
            if let Some(l) = locks::get(&t).filter(|l| l.store == s.store() && (l.path == s.key() || (l.deep && s.key().starts_with(&format!("{}/", l.path.trim_end_matches('/')))))) {
                return match locks::refresh(&l.token, user.id, secs) {
                    Some(l) => Ok(lock_answer(StatusCode::OK, &l, &href)),
                    None => Err(AppError::new(StatusCode::FORBIDDEN, "not your lock")),
                };
            }
        }
        return Err(AppError::new(StatusCode::PRECONDITION_FAILED, "no such lock (it ended)"));
    }
    let doc = xml::parse(&text).ok_or_else(|| AppError::bad("not XML"))?;
    if !doc.is("DAV:", "lockinfo") {
        return Err(AppError::bad("not a lockinfo"));
    }
    let exclusive = !doc.kid("DAV:", "lockscope").is_some_and(|k| k.kid("DAV:", "shared").is_some());
    let (owner, owner_href) = match doc.kid("DAV:", "owner") {
        Some(o) => match o.kid("DAV:", "href") {
            Some(href) => (href.all_text().trim().to_string(), true),
            None => (o.all_text().trim().to_string(), false),
        },
        None => (String::new(), false),
    };
    let deep = dir && !matches!(depth(h), Some("0"));
    if cur.is_none() {
        parent_is_folder(s).await?;
        if locks::may_change(&s.store(), &s.key(), false, user.id, &tokens(h)).is_err() {
            return Ok(locked(&href, true));
        }
    }
    let (store, key) = (s.store(), s.key());
    let want = locks::Want { store: &store, path: &key, user_id: user.id, user: &user.username, owner: &owner, owner_href, exclusive, deep, secs };
    let l = match locks::take(&want, &edits::editors(&store, &key)) {
        Ok(l) => l,
        Err(holder) => {
            tracing::debug!("dav: {} wanted a lock of {key}, {} has it in {}", user.username, holder.user, holder.app);
            return Ok(locked(&href, true));
        }
    };
    let mut status = StatusCode::OK;
    if cur.is_none() {
        // a lock of a name not taken yet makes an empty file there (RFC 4918, 7.3)
        let empty: ByteStream = Box::pin(futures_util::stream::empty());
        if let Err(e) = s.t.backend.write(&s.t.path, empty).await {
            locks::release(&l.token, user.id);
            return Err(e.into());
        }
        app.sizes.touch(&files::store_id(s.t.owner, s.t.mount), &s.t.path);
        status = StatusCode::CREATED;
    }
    files::note(1, "lock", &user.username, s.t.owner, s.t.mount, s.t.group.as_deref(), &s.t.path, None, None, "dav");
    edits::lock_changed(&store, &key, Some(&l));
    Ok(lock_answer(status, &l, &href))
}

async fn unlock(user: &User, at: &At, h: &HeaderMap) -> Res<Response> {
    let s = spot(at, "unlocked")?;
    let token = header_str(h, "lock-token").map(|t| t.trim_start_matches('<').trim_end_matches('>').trim().to_string()).ok_or_else(|| AppError::bad("no Lock-Token"))?;
    let Some(l) = locks::get(&token) else { return Err(AppError::new(StatusCode::CONFLICT, "no such lock (it ended)")) };
    if l.store != s.store() || !(l.path == s.key() || (l.deep && s.key().starts_with(&format!("{}/", l.path.trim_end_matches('/'))))) {
        return Err(AppError::new(StatusCode::CONFLICT, "not a lock of this"));
    }
    if locks::release(&token, user.id).is_none() {
        return Err(AppError::new(StatusCode::FORBIDDEN, "not your lock"));
    }
    files::note(1, "unlock", &user.username, s.t.owner, s.t.mount, s.t.group.as_deref(), &RelPath::parse(&l.path).unwrap_or_default(), None, None, "dav");
    edits::lock_changed(&l.store, &l.path, None);
    Ok(StatusCode::NO_CONTENT.into_response())
}

/* ---- the desktop app's questions (the same password) ---- */

fn desktop_user(app: &App, req: &Request) -> Result<User, Response> {
    signed_in(app, req.headers(), req.extensions().get::<Remote>().map(|r| r.0))
}

/// Who the password is, and their places with their addresses here.
async fn desktop_me(State(app): State<Arc<App>>, req: Request) -> Response {
    let user = match desktop_user(&app, &req) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let pl = match places(&app, &user) {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let top: Vec<Value> = pl.top.iter().filter_map(|(n, l)| l.as_ref().map(|l| json!({ "name": n, "loc": l, "href": format!("{ROOT}/{}/", enc(n)) }))).collect();
    let shared_name = pl.top.iter().find(|(_, l)| l.is_none()).map(|(n, _)| n.clone()).unwrap_or_else(|| SHARED.into());
    let shared: Vec<Value> = pl.shared.iter().map(|(n, l)| json!({ "name": n, "loc": l, "href": format!("{ROOT}/{}/{}", enc(&shared_name), enc(n)) })).collect();
    // Round 59: the look the account chose in osada (the app paints itself the same)
    let look = crate::osada1::users::look_of(&app, &user);
    Json(json!({ "user": user.username, "version": env!("CARGO_PKG_VERSION"), "dav": format!("{ROOT}/"), "places": top, "shared_folder": shared_name, "shared": shared, "look": look, "craft": crate::osada1::craft::about() })).into_response()
}

/// A file's details for the desktop app before it opens it: who has it (`lock`) and who has it
/// open in osada's pages (`open`), whether it may write it, its etag.
async fn desktop_who(State(app): State<Arc<App>>, Path(p): Path<HashMap<String, String>>, req: Request) -> Response {
    let user = match desktop_user(&app, &req) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let r: Res<Value> = async {
        let loc = p.get("loc").cloned().unwrap_or_default();
        let t = files::resolve(&app, &user, &loc, p.get("path").map_or("", String::as_str)).await?;
        let e = t.backend.stat(&t.path).await?;
        let store = files::store_of(&t);
        let key = t.path.to_string();
        let lock = locks::blocking(&store, &key, false).first().map(|l| l.json(user.id));
        let open: Vec<Value> = edits::open_now(&store, &key)
            .into_iter()
            .map(|(uid, name, since, view)| json!({ "user": name, "since": since, "view": view, "me": uid == user.id }))
            .collect();
        let rel = t.rel();
        Ok(json!({
            "name": t.name(&t.path), "dir": e.is_dir, "size": e.size, "mtime": e.mtime, "etag": e.etag(), "write": t.write,
            "lock": lock, "open": open, "href": format!("{ROOT}/~{loc}{}", http_util::encode_path(&rel)),
        }))
    }
    .await;
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

/* ---- the passwords (settings, the login cookie) ---- */

async fn list_pw(State(app): State<Arc<App>>, user: User) -> Res<Json<Value>> {
    let v = app.db.with(|c| {
        let mut st = c.prepare("SELECT id, name, created, last_used FROM dav_passwords WHERE user_id = ?1 ORDER BY created DESC")?;
        let v = st
            .query_map([user.id], |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?, "last_used": r.get::<_, Option<i64>>(3)? })))?
            .collect::<rusqlite::Result<Vec<_>>>();
        v
    })?;
    Ok(Json(json!({ "user": user.username, "dav": format!("{ROOT}/"), "passwords": v })))
}

#[derive(Deserialize)]
struct CreatePw {
    name: String,
}

/// The password is only ever in this answer; osada keeps its hash.
async fn create_pw(State(app): State<Arc<App>>, user: User, Json(req): Json<CreatePw>) -> Res<Json<Value>> {
    let name: String = req.name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    let name = if name.is_empty() { "WebDAV".to_string() } else { name };
    let n: i64 = app.db.with(|c| c.query_row("SELECT count(*) FROM dav_passwords WHERE user_id = ?1", [user.id], |r| r.get(0)))?;
    if n >= PW_MAX {
        return Err(AppError::bad(format!("{PW_MAX} passwords at most; remove the ones no longer used")));
    }
    let pw = format!("{PW_PREFIX}{}", crypto::random_token(24));
    let id = app.db.with(|c| {
        c.execute(
            "INSERT INTO dav_passwords (user_id, name, token_hash, created) VALUES (?1, ?2, ?3, ?4)",
            params![user.id, name, crypto::sha256_hex(&pw), now()],
        )?;
        Ok(c.last_insert_rowid())
    })?;
    crate::activity::record(1, "files", "dav_password_made", &user.username, &name, json!({ "id": id }), None);
    Ok(Json(json!({ "id": id, "name": name, "password": pw, "user": user.username, "dav": format!("{ROOT}/") })))
}

async fn remove_pw(State(app): State<Arc<App>>, user: User, Path(id): Path<i64>) -> Res<Json<Value>> {
    let n = app.db.with(|c| c.execute("DELETE FROM dav_passwords WHERE id = ?1 AND user_id = ?2", [id, user.id]))?;
    if n == 0 {
        return Err(AppError::not_found());
    }
    crate::activity::record(1, "files", "dav_password_removed", &user.username, &id.to_string(), json!({}), None);
    Ok(Json(json!({ "ok": true })))
}

/* ---- the XML of requests ---- */

/// Just what WebDAV's request bodies need: elements with their namespaces resolved, and their text.
/// No DTDs (a document with one is refused), so no entities but the five and numbered ones.
pub mod xml {
    use std::collections::HashMap;

    #[derive(Debug, Default)]
    pub struct El {
        pub ns: String,
        pub name: String,
        pub kids: Vec<El>,
        pub text: String,
    }

    impl El {
        pub fn is(&self, ns: &str, name: &str) -> bool {
            self.ns == ns && self.name == name
        }
        pub fn kid(&self, ns: &str, name: &str) -> Option<&El> {
            self.kids.iter().find(|k| k.is(ns, name))
        }
        /// Its text and its children's, in order of the children (text first).
        pub fn all_text(&self) -> String {
            let mut s = self.text.clone();
            for k in &self.kids {
                s.push_str(&k.all_text());
            }
            s
        }
    }

    fn unescape(s: &str) -> String {
        if !s.contains('&') {
            return s.to_string();
        }
        let mut o = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find('&') {
            o.push_str(&rest[..i]);
            rest = &rest[i..];
            // an entity is short: looking for the end of each & further on takes its square (Round 66)
            let Some(j) = rest.bytes().take(12).position(|b| b == b';') else {
                o.push('&');
                rest = &rest[1..];
                continue;
            };
            let ent = &rest[1..j];
            let c = match ent {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => ent
                    .strip_prefix("#x")
                    .or_else(|| ent.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            match c {
                Some(c) => {
                    o.push(c);
                    rest = &rest[j + 1..];
                }
                None => {
                    o.push('&');
                    rest = &rest[1..];
                }
            }
        }
        o.push_str(rest);
        o
    }

    /// The end of a tag starting at `i` (its `>`), quotes respected.
    fn tag_end(s: &str, i: usize) -> Option<usize> {
        let b = s.as_bytes();
        let mut q = 0u8;
        for (k, &c) in b.iter().enumerate().skip(i + 1) {
            match (q, c) {
                (0, b'"' | b'\'') => q = c,
                (0, b'>') => return Some(k),
                (x, c) if x == c => q = 0,
                _ => {}
            }
        }
        None
    }

    fn attrs(s: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut rest = s.trim();
        while !rest.is_empty() {
            let Some(eq) = rest.find('=') else { break };
            let key = rest[..eq].trim().to_string();
            let after = rest[eq + 1..].trim_start();
            let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
            let Some(end) = after[1..].find(q) else { break };
            out.push((key, unescape(&after[1..1 + end])));
            rest = after[end + 2..].trim_start();
        }
        out
    }

    pub fn parse(s: &str) -> Option<El> {
        let s = s.trim_start_matches('\u{feff}');
        let mut stack: Vec<(El, String, HashMap<String, String>)> = Vec::new();
        let mut scope: HashMap<String, String> = HashMap::new();
        let mut root: Option<El> = None;
        let mut i = 0;
        // no request is near these: each element keeps the names it sees
        let (mut els, mut names) = (0u32, 0u32);
        while i < s.len() {
            let r = &s[i..];
            if r.starts_with('<') {
                if r.starts_with("<?") {
                    i += r.find("?>")? + 2;
                    continue;
                }
                if r.starts_with("<!--") {
                    i += r.find("-->")? + 3;
                    continue;
                }
                if let Some(c) = r.strip_prefix("<![CDATA[") {
                    let end = c.find("]]>")?;
                    stack.last_mut()?.0.text.push_str(&c[..end]);
                    i += 9 + end + 3;
                    continue;
                }
                if r.starts_with("<!") {
                    return None;
                }
                let end = tag_end(s, i)?;
                let inner = &s[i + 1..end];
                i = end + 1;
                if let Some(name) = inner.strip_prefix('/') {
                    let (el, qn, saved) = stack.pop()?;
                    if name.trim() != qn {
                        return None;
                    }
                    scope = saved;
                    match stack.last_mut() {
                        Some(p) => p.0.kids.push(el),
                        None => root = Some(el),
                    }
                    continue;
                }
                let closed = inner.ends_with('/');
                let inner = inner.trim_end_matches('/');
                let (qn, rest) = inner.split_once(|c: char| c.is_whitespace()).unwrap_or((inner, ""));
                els += 1;
                let saved = scope.clone();
                for (k, v) in attrs(rest) {
                    if k == "xmlns" {
                        scope.insert(String::new(), v);
                    } else if let Some(p) = k.strip_prefix("xmlns:") {
                        scope.insert(p.to_string(), v);
                    }
                }
                if scope.len() != saved.len() {
                    names += 1;
                }
                if els > 2000 || names > 200 || scope.len() > 40 {
                    return None;
                }
                let (prefix, local) = qn.split_once(':').unwrap_or(("", qn));
                let el = El { ns: scope.get(prefix).cloned().unwrap_or_default(), name: local.to_string(), ..Default::default() };
                if closed {
                    scope = saved;
                    match stack.last_mut() {
                        Some(p) => p.0.kids.push(el),
                        None => root = Some(el),
                    }
                } else {
                    if stack.len() >= 64 {
                        return None;
                    }
                    stack.push((el, qn.to_string(), saved));
                }
            } else {
                let end = r.find('<').unwrap_or(r.len());
                if let Some(top) = stack.last_mut() {
                    top.0.text.push_str(&unescape(&r[..end]));
                }
                i += end;
            }
        }
        if !stack.is_empty() {
            return None;
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_of_requests() {
        let d = xml::parse(r#"<?xml version="1.0" encoding="utf-8" ?><D:propfind xmlns:D="DAV:"><D:prop><D:getetag/><Z:Win32FileAttributes xmlns:Z="urn:schemas-microsoft-com:"/><displayname xmlns="DAV:"/></D:prop></D:propfind>"#).unwrap();
        assert!(d.is("DAV:", "propfind"));
        let p = d.kid("DAV:", "prop").unwrap();
        let names: Vec<(&str, &str)> = p.kids.iter().map(|k| (k.ns.as_str(), k.name.as_str())).collect();
        assert_eq!(names, vec![("DAV:", "getetag"), ("urn:schemas-microsoft-com:", "Win32FileAttributes"), ("DAV:", "displayname")]);
        let l = xml::parse("<?xml version=\"1.0\"?>\n<a:lockinfo xmlns:a='DAV:'>\n <a:lockscope><a:exclusive/></a:lockscope><a:locktype><a:write/></a:locktype>\n <a:owner><a:href>osada desktop &amp; jana-pc</a:href></a:owner></a:lockinfo>").unwrap();
        assert_eq!(l.kid("DAV:", "owner").unwrap().kid("DAV:", "href").unwrap().all_text(), "osada desktop & jana-pc");
        assert!(l.kid("DAV:", "lockscope").unwrap().kid("DAV:", "exclusive").is_some());
        // LibreOffice's: the owner as text
        let lo = xml::parse(r#"<lockinfo xmlns="DAV:"><lockscope><exclusive/></lockscope><locktype><write/></locktype><owner>LibreOffice - Jana</owner></lockinfo>"#).unwrap();
        assert_eq!(lo.kid("DAV:", "owner").unwrap().all_text(), "LibreOffice - Jana");
        // no DTDs, nothing unclosed, nothing crossed
        assert!(xml::parse(r#"<!DOCTYPE x [<!ENTITY a "b">]><x>&a;</x>"#).is_none());
        assert!(xml::parse("<a><b></a></b>").is_none());
        assert!(xml::parse("<a>").is_none());
        // a megabyte made to take long (Round 66)
        let t = std::time::Instant::now();
        assert!(xml::parse(&format!("<a>{}</a>", "&".repeat(1 << 20))).is_some());
        let many: String = (0..5000).map(|i| format!("<b xmlns:n{i}='u'>")).collect();
        assert!(xml::parse(&many).is_none());
        assert!(xml::parse(&format!("<a>{}</a>", "<b/>".repeat(200_000))).is_none());
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
        assert_eq!(xml::parse("<a>& \u{159}\u{159}\u{159}\u{159}\u{159}\u{159}\u{159};</a>").unwrap().text, "& \u{159}\u{159}\u{159}\u{159}\u{159}\u{159}\u{159};");
        assert_eq!(xml::parse("<a>&#x41;&#66;&lt;&bogus;</a>").unwrap().text, "AB<&bogus;");
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(segments("/dav").unwrap(), Vec::<String>::new());
        assert_eq!(segments("/dav/").unwrap(), Vec::<String>::new());
        assert_eq!(segments("/dav/Home/a%20b/%C4%8D.odt").unwrap(), vec!["Home", "a b", "č.odt"]);
        assert!(segments("/dav/Home/%2E%2E/x").is_err());
        assert!(segments("/davx").is_err());
        let mut v = vec![("Home".to_string(), 1), ("home".to_string(), 2), ("Home".to_string(), 3), ("x".into(), 4)];
        unique(&mut v);
        let n: Vec<&str> = v.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(n, vec!["Home", "home (2)", "Home (3)", "x"]);
        assert_eq!(seg_name("a/b"), "a-b");
        assert_eq!(seg_name(".."), "_");
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_796_428_800), "2026-12-05T00:00:00Z");
        assert_eq!(empty_el("urn:x", "Foo"), Some("<x:Foo xmlns:x=\"urn:x\"/>".into()));
        assert_eq!(empty_el("DAV:", "bad name"), None);
        assert_eq!(esc("<a&\"b'>"), "&lt;a&amp;&quot;b&apos;&gt;");
    }

    #[test]
    fn a_lock_and_its_xml() {
        let l = locks::take(
            &locks::Want { store: "dt-1", path: "/a.odt", user_id: 1, user: "jana", owner: "osada desktop", owner_href: true, exclusive: true, deep: false, secs: 300 },
            &[],
        )
        .unwrap();
        let x = lock_of(&l, "/dav/Home/a.odt");
        assert!(x.contains("<D:exclusive/>") && x.contains("<D:depth>0</D:depth>") && x.contains("<D:owner><D:href>osada desktop</D:href></D:owner>"));
        assert!(x.contains(&format!("<D:locktoken><D:href>{}</D:href></D:locktoken>", l.token)));
        let r = lock_answer(StatusCode::OK, &l, "/dav/Home/a.odt");
        assert_eq!(r.headers().get("lock-token").unwrap().to_str().unwrap(), format!("<{}>", l.token));
        locks::release(&l.token, 1);
    }
}
