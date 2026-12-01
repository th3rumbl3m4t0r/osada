//! Ready-made views of office files (Round 31): how a document looks, made by the LibreOffice in
//! the browser that saved it (or opened it), kept beside the file, so that opening it shows it at
//! once without starting LibreOffice. Nothing is rendered here: the server keeps what browsers
//! made, which keeps it light however many people use it.
//!
//! - `PUT /api/rendition/<loc>/<path>?etag=<the file's etag>&part=<part>`: a part of the view of
//!   the file as it is at that etag. Only someone who may change the file may give one (a view
//!   can show anything, so it is trusted as the file is). An etag that is not the file's any more
//!   is refused (409): the view would be of an older version.
//! - `GET /api/rendition/<loc>/<path>`: `{etag, parts}`, the parts there for the file as it is now.
//! - `GET /api/rendition/<loc>/<path>?part=<part>`: the part.
//! - `GET /api/renditions/missing/<loc>/<folder>` (Round 34): the office files of a folder with no
//!   view of their version yet, for someone who may change them (who else may not give one): a
//!   browser that can makes theirs while the person stays on the folder (static1/viewer.js).
//!
//! The parts: `pdf` (text documents, presentations, drawings: their pages), `html` (spreadsheets:
//! their sheets as LibreOffice writes them for the web), `json` (what goes with it: the file's
//! comments, a sheet's grid; Round 32). An html part is served sandboxed (no scripts, nothing from
//! elsewhere); osada's file page reads it and shows what it may of it (static1/sheetview.js).
//!
//! On disk: `<data>/renditions/<store>/<sha256 of the path>/<etag>.<part>`. A new version's parts
//! replace the older ones; a view nobody opened for 90 days goes (the next opening makes another).

use std::{
    collections::HashMap,
    path::{Path as FsPath, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::osada1::{
    auth::User,
    error::{AppError, Res},
    files::{self, store_of},
    App,
};

/// The parts and their types.
/// Round 36: `ods`, a spreadsheet not in ODS as LibreOffice writes it in ODS (what the office's look
/// of it reads).
const PARTS: &[(&str, &str)] = &[("pdf", "application/pdf"), ("html", "text/html; charset=utf-8"), ("json", "application/json"), ("ods", "application/vnd.oasis.opendocument.spreadsheet")];
/// A part bigger than this is refused.
const PART_MAX: u64 = 64 << 20;
/// Not opened for this long: gone.
const KEEP: Duration = Duration::from_secs(90 * 86400);
/// An opening marks a view as used at most this often.
const TOUCH: Duration = Duration::from_secs(86400);

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/rendition/{loc}", get(get_part).put(put_part))
        .route("/api/rendition/{loc}/{*path}", get(get_part).put(put_part))
        .route("/api/renditions/missing/{loc}", get(missing))
        .route("/api/renditions/missing/{loc}/{*path}", get(missing))
}

/// The files LibreOffice makes views of: text documents, spreadsheets, presentations, drawings
/// (static1/util.js KINDS doc, sheet, slides).
const OFFICE: &[&str] = &[
    "odt", "ott", "docx", "docm", "dotx", "dotm", "doc", "dot", "ods", "ots", "xlsx", "xlsm", "xltx", "xltm", "xls", "xlt", "odp", "otp", "odg", "otg",
    "pptx", "pptm", "potx", "potm", "ppsx", "ppsm", "ppt", "pps", "pot",
];
/// A file bigger than this waits for someone to open it.
const MAKE_MAX: u64 = 30 << 20;
/// At most this many at a time.
const MISSING_MAX: usize = 50;

/// A spreadsheet in another format than ODS (xlsx, xls, csv in the office's list…).
fn sheet_not_ods(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, x)| matches!(x.to_ascii_lowercase().as_str(), "xlsx" | "xlsm" | "xls" | "xltx" | "xltm" | "xlt" | "ots"))
}

fn office_file(name: &str) -> bool {
    !name.starts_with('.') && name.rsplit_once('.').is_some_and(|(_, x)| OFFICE.contains(&x.to_ascii_lowercase().as_str()))
}

/// The office files of a folder with no view of their version yet (the smaller first).
async fn missing(State(app): State<Arc<App>>, user: User, Path(p): Path<HashMap<String, String>>) -> Res<Json<Value>> {
    let (loc, sub) = loc_sub(&p);
    let t = files::resolve(&app, &user, &loc, &sub).await?;
    if !t.write {
        return Ok(Json(json!({ "files": [] })));
    }
    let store = store_of(&t);
    let mut out = vec![];
    for e in t.backend.list(&t.path).await? {
        if e.is_dir || e.size == 0 || e.size > MAKE_MAX || !office_file(&e.name) {
            continue;
        }
        let (Some(tag), Ok(path)) = (etag_name(&e.etag()), t.path.child(&e.name)) else { continue };
        let parts = parts_of(&dir_of(&app.cfg.data, &store, &path.to_string()), &tag);
        // Round 36: a spreadsheet not in ODS also wants LibreOffice's ODS of it (the office's look)
        if (!parts.contains(&"pdf") && !parts.contains(&"html")) || (sheet_not_ods(&e.name) && !parts.contains(&"ods")) {
            out.push((e.size, e.name.clone(), e.etag()));
        }
    }
    out.sort();
    out.truncate(MISSING_MAX);
    Ok(Json(json!({ "files": out.into_iter().map(|(size, name, etag)| json!({ "name": name, "etag": etag, "size": size })).collect::<Vec<_>>() })))
}

/// The folder of one file's views.
fn dir_of(data: &FsPath, store: &str, path: &str) -> PathBuf {
    let h = Sha256::digest(path.as_bytes());
    data.join("renditions").join(store).join(hex::encode(&h[..16]))
}

/// An etag as a file name: `"1f-6a2c-3b"` → `1f-6a2c-3b`; None if it is not one of ours.
fn etag_name(etag: &str) -> Option<String> {
    let t = etag.trim().trim_start_matches("W/").trim_matches('"');
    (!t.is_empty() && t.len() <= 80 && t.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then(|| t.to_string())
}

fn type_of(part: &str) -> Option<&'static str> {
    PARTS.iter().find(|p| p.0 == part).map(|p| p.1)
}

/// The parts there for `tag`.
fn parts_of(dir: &FsPath, tag: &str) -> Vec<&'static str> {
    PARTS.iter().filter(|(p, _)| dir.join(format!("{tag}.{p}")).is_file()).map(|p| p.0).collect()
}

#[derive(Deserialize)]
struct Q {
    part: Option<String>,
    etag: Option<String>,
}

fn loc_sub(p: &HashMap<String, String>) -> (String, String) {
    (p.get("loc").cloned().unwrap_or_default(), p.get("path").cloned().unwrap_or_default())
}

async fn get_part(State(app): State<Arc<App>>, user: User, Path(p): Path<HashMap<String, String>>, Query(q): Query<Q>, headers: HeaderMap) -> Res<Response> {
    let (loc, sub) = loc_sub(&p);
    let t = files::resolve(&app, &user, &loc, &sub).await?;
    let e = t.backend.stat(&t.path).await?;
    if e.is_dir {
        return Err(AppError::bad("a folder"));
    }
    let etag = e.etag();
    let tag = etag_name(&etag).ok_or_else(AppError::not_found)?;
    let dir = dir_of(&app.cfg.data, &store_of(&t), &t.path.to_string());
    let Some(part) = q.part else {
        return Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({ "etag": etag, "parts": parts_of(&dir, &tag) }))).into_response());
    };
    let ty = type_of(&part).ok_or_else(|| AppError::bad("no such part"))?;
    let file = dir.join(format!("{tag}.{part}"));
    let f = match tokio::fs::File::open(&file).await {
        Ok(f) => f,
        Err(_) => return Err(AppError::not_found()),
    };
    let meta = f.metadata().await.map_err(|e| AppError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    // used: kept for another while (at most once a day)
    if meta.modified().ok().and_then(|m| SystemTime::now().duration_since(m).ok()).is_some_and(|d| d > TOUCH) {
        if let Ok(touch) = std::fs::File::open(&file) {
            let _ = touch.set_modified(SystemTime::now());
        }
    }
    let ours = format!("\"{tag}-{part}\"");
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|x| x.trim() == ours)) {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, ours)]).into_response());
    }
    let mut r = Response::new(Body::from_stream(tokio_util::io::ReaderStream::new(f)));
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, ty.parse().expect("a type"));
    h.insert(header::CONTENT_LENGTH, meta.len().into());
    h.insert(header::CACHE_CONTROL, "private, no-cache".parse().expect("a value"));
    h.insert(header::ETAG, ours.parse().map_err(|_| AppError::bad("etag"))?);
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().expect("a value"));
    // made in someone's browser: shown, never run
    h.insert(header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:".parse().expect("a value"));
    Ok(r)
}

async fn put_part(State(app): State<Arc<App>>, user: User, Path(p): Path<HashMap<String, String>>, Query(q): Query<Q>, body: Body) -> Res<Json<Value>> {
    let (loc, sub) = loc_sub(&p);
    let t = files::resolve(&app, &user, &loc, &sub).await?;
    if !t.write {
        return Err(AppError::forbidden());
    }
    let part = q.part.unwrap_or_default();
    type_of(&part).ok_or_else(|| AppError::bad("no such part"))?;
    let want = q.etag.as_deref().and_then(etag_name).ok_or_else(|| AppError::bad("which version (etag)"))?;
    let e = t.backend.stat(&t.path).await?;
    if e.is_dir {
        return Err(AppError::bad("a folder"));
    }
    let etag = e.etag();
    if etag_name(&etag).as_deref() != Some(want.as_str()) {
        return Err(AppError::conflict("the file changed since: a view of the older version is not kept"));
    }
    let path = t.path.to_string();
    let store = store_of(&t);
    let dir = dir_of(&app.cfg.data, &store, &path);
    let io = |e: std::io::Error| AppError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    tokio::fs::create_dir_all(&dir).await.map_err(io)?;
    let tmp = dir.join(format!(".{want}.{part}.{}", crate::osada1::crypto::random_token(6)));
    let mut f = tokio::fs::File::create(&tmp).await.map_err(io)?;
    let mut n = 0u64;
    let mut s = body.into_data_stream();
    while let Some(chunk) = s.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(err) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(AppError::bad(format!("the upload broke off: {err}")));
            }
        };
        n += chunk.len() as u64;
        if n > PART_MAX {
            drop(f);
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too big for a view"));
        }
        f.write_all(&chunk).await.map_err(io)?;
    }
    f.flush().await.map_err(io)?;
    drop(f);
    tokio::fs::rename(&tmp, dir.join(format!("{want}.{part}"))).await.map_err(io)?;
    // the older versions' views go
    let keep = format!("{want}.");
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(x)) = rd.next_entry().await {
            let name = x.file_name().to_string_lossy().to_string();
            if !name.starts_with(&keep) && !name.starts_with('.') {
                let _ = tokio::fs::remove_file(x.path()).await;
            }
        }
    }
    // the comments that waited for the file are in this view (comments.rs, Round 32)
    if part == "json" {
        crate::osada1::comments::rendered(&app, &store, &path);
    }
    crate::osada1::edits::rendered(&store, &path, &etag);
    Ok(Json(json!({ "etag": etag, "part": part, "size": n })))
}

/// Removes the views nobody opened for 90 days, and uploads that broke off (once a day).
pub async fn sweep(data: PathBuf) {
    let mut tick = tokio::time::interval(Duration::from_secs(86400));
    loop {
        tick.tick().await;
        let root = data.join("renditions");
        let _ = tokio::task::spawn_blocking(move || prune(&root, SystemTime::now())).await;
    }
}

fn prune(root: &FsPath, now: SystemTime) -> usize {
    let mut gone = 0;
    let Ok(stores) = std::fs::read_dir(root) else { return 0 };
    for store in stores.flatten() {
        let Ok(files) = std::fs::read_dir(store.path()) else { continue };
        for file in files.flatten() {
            let Ok(parts) = std::fs::read_dir(file.path()) else { continue };
            for part in parts.flatten() {
                let old = part.metadata().ok().and_then(|m| m.modified().ok()).and_then(|m| now.duration_since(m).ok());
                let broke = part.file_name().to_string_lossy().starts_with('.') && old.is_some_and(|d| d > TOUCH);
                if broke || old.is_some_and(|d| d > KEEP) {
                    if std::fs::remove_file(part.path()).is_ok() {
                        gone += 1;
                    }
                }
            }
            let _ = std::fs::remove_dir(file.path());
        }
        let _ = std::fs::remove_dir(store.path());
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_files() {
        for n in ["a.odt", "B.DOCX", "c.xls", "d.odp", "e.pptx", "f.odg"] {
            assert!(office_file(n), "{n}");
        }
        for n in ["a.txt", "b.csv", "c.rtf", ".d.odt", "odt", "e.pdf"] {
            assert!(!office_file(n), "{n}");
        }
    }

    #[test]
    fn sheets_not_ods_want_an_ods_view() {
        for n in ["a.xlsx", "B.XLS", "c.xlsm", "d.ots"] {
            assert!(sheet_not_ods(n), "{n}");
        }
        for n in ["a.ods", "b.odt", "c.docx", "d.xlsx.odt"] {
            assert!(!sheet_not_ods(n), "{n}");
        }
    }

    #[test]
    fn etags_as_names() {
        assert_eq!(etag_name("\"1f-6a2c-3b\"").as_deref(), Some("1f-6a2c-3b"));
        assert_eq!(etag_name("W/\"a-b\"").as_deref(), Some("a-b"));
        assert_eq!(etag_name("\"../x\""), None);
        assert_eq!(etag_name(""), None);
        assert_eq!(etag_name("\"\""), None);
    }

    #[test]
    fn a_file_has_its_folder() {
        let d = FsPath::new("/data");
        let a = dir_of(d, "u1", "a/b.docx");
        assert!(a.starts_with("/data/renditions/u1/"));
        assert_ne!(a, dir_of(d, "u1", "a/c.docx"));
        assert_ne!(a, dir_of(d, "u2", "a/b.docx"));
        assert_ne!(a, dir_of(d, "m3", "a/b.docx"));
        assert_eq!(a, dir_of(d, "u1", "a/b.docx"));
    }

    #[test]
    fn old_views_go() {
        let root = std::env::temp_dir().join(format!("osada-rend-{}", std::process::id()));
        let f = root.join("s1").join("abc");
        std::fs::create_dir_all(&f).unwrap();
        std::fs::write(f.join("1-2-3.pdf"), b"%PDF").unwrap();
        std::fs::write(f.join(".1-2-3.pdf.x"), b"half").unwrap();
        std::fs::write(f.join("1-2-3.json"), b"{}").unwrap();
        assert_eq!(parts_of(&f, "1-2-3"), vec!["pdf", "json"]);
        // nothing old yet
        assert_eq!(prune(&root, SystemTime::now()), 0);
        // two days on: the broken upload goes
        assert_eq!(prune(&root, SystemTime::now() + 2 * TOUCH), 1);
        // 91 days on: everything, and the folders
        assert_eq!(prune(&root, SystemTime::now() + KEEP + TOUCH), 2);
        assert!(!root.join("s1").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
