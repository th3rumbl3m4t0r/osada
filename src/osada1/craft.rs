//! The Craft apps in the browser (Round 62): WordCraft, GridCraft and DeckCraft, the editors for
//! Word's, Excel's and PowerPoint's formats. They are not in the binary (some 60 MB): the package
//! `osada-office` has them, for this osada's PIN (deploy/craft/craft.lock, the versions this osada
//! was built and tested with), as `<OSADA_CRAFT, else /usr/share/osada/craft>/<PIN>/<app>/`. Where
//! they are not, documents open in LibreOffice as before.
//!
//! - `/craft/open?loc=&path=[&ro=1][&w=1][&back=]`: osada's page around an app (static1/craft.*)
//! - `/craft/<PIN>/<app>/<file>`: the app's files; what is under a PIN never changes

use std::{
    path::{Path as FsPath, PathBuf},
    sync::{Arc, LazyLock},
};

use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio_util::io::ReaderStream;

use crate::osada1::{auth::User, error::AppError, App};

/// The apps this osada goes with: `KEY=value` lines (craft.sh's own file).
const LOCK: &str = include_str!("../../deploy/craft/craft.lock");

pub fn pinned(key: &str) -> &'static str {
    LOCK.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| *k == key).map_or("", |(_, v)| v.trim())
}

pub fn pin() -> &'static str {
    pinned("PIN")
}

/// Where the apps for this osada are.
static DIR: LazyLock<PathBuf> = LazyLock::new(|| std::env::var_os("OSADA_CRAFT").map_or_else(|| "/usr/share/osada/craft".into(), PathBuf::from).join(pin()));

/// Each app: what it is called in osada, its folder and the format it is the editor for.
const APPS: &[(&str, &str, &str)] = &[("word", "wordcraft", "docx"), ("grid", "gridcraft", "xlsx"), ("deck", "deckcraft", "pptx")];

/// What `/api/me` says of them: none, when there are none here.
pub fn about() -> Value {
    let apps: serde_json::Map<String, Value> = APPS
        .iter()
        .filter(|(_, dir, _)| DIR.join(dir).join(format!("{dir}_bg.wasm")).is_file())
        .map(|(name, dir, ext)| (name.to_string(), json!({ "ext": ext, "dir": dir, "version": pinned(&format!("{}_TAG", dir.to_ascii_uppercase())) })))
        .collect();
    if apps.is_empty() { Value::Null } else { json!({ "pin": pin(), "apps": apps }) }
}

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/craft/open", get(page)).route("/craft/{pin}/{app}/{*file}", get(file)).route("/api/craft", get(apps))
}

/// The apps and their versions, for the desktop program.
async fn apps(_: User) -> Json<Value> {
    Json(about())
}

async fn page(State(app): State<Arc<App>>) -> Response {
    app.assets.craft_page()
}

fn ctype(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "txt" | "md" => "text/plain; charset=utf-8",
        "ttf" | "otf" => "font/sfnt",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn takes(h: &HeaderMap, enc: &str) -> bool {
    h.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).any(|t| {
        let mut p = t.split(';').map(str::trim);
        p.next().is_some_and(|n| n.eq_ignore_ascii_case(enc)) && !p.any(|q| q.strip_prefix("q=").and_then(|q| q.parse::<f32>().ok()) == Some(0.0))
    })
}

/// A plain name in the app's folder.
fn clean(app: &str, rest: &str) -> Option<PathBuf> {
    let ok = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    (APPS.iter().any(|a| a.1 == app) && rest.split('/').all(ok)).then(|| FsPath::new(app).join(rest))
}

async fn file(State(app): State<Arc<App>>, _: User, Path((of, name, rest)): Path<(String, String, String)>, headers: HeaderMap) -> Response {
    let Some(rel) = clean(&name, &rest).filter(|_| of == pin()) else { return AppError::not_found().into_response() };
    let plain = DIR.join(rel);
    for (enc, ext) in [("br", ".br"), ("gzip", ".gz"), ("", "")] {
        if !enc.is_empty() && !takes(&headers, enc) {
            continue;
        }
        let mut p = plain.clone().into_os_string();
        p.push(ext);
        let Ok(f) = tokio::fs::File::open(&p).await else { continue };
        let Some(size) = f.metadata().await.ok().filter(|m| m.is_file()).map(|m| m.len()) else { continue };
        let etag = format!("\"{of}-{size:x}{enc}\"");
        let mut b = Response::builder()
            .header(header::ETAG, &etag)
            .header(header::CACHE_CONTROL, "private, max-age=31536000, immutable")
            .header(header::VARY, "accept-encoding")
            .header(header::CONTENT_TYPE, ctype(&rest));
        if !enc.is_empty() {
            b = b.header(header::CONTENT_ENCODING, enc);
        }
        if headers.get(header::IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == etag.as_bytes()) {
            return b.status(StatusCode::NOT_MODIFIED).body(Body::empty()).expect("a response");
        }
        // an edge asks whether its copy will do (http_util::serve's way)
        if headers.get("x-shelf-probe").is_some_and(|v| v == "1") {
            let key = hex::encode(Sha256::digest(format!("{}\0craft\0{of}/{name}/{rest}{ext}", app.cache_secret)));
            return b.header("x-shelf-cache", key).header("x-shelf-size", size).body(Body::empty()).expect("a response");
        }
        return b.header(header::CONTENT_LENGTH, size).body(Body::from_stream(ReaderStream::with_capacity(f, 256 * 1024))).expect("a response");
    }
    AppError::not_found().into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_says_what_goes_with_this_osada() {
        assert!(pin().parse::<u32>().is_ok());
        for (_, app, _) in APPS {
            let up = app.to_ascii_uppercase();
            assert!(pinned(&format!("{up}_TAG")).starts_with('v'), "{app}");
            assert_eq!(pinned(&format!("{up}_REV")).len(), 40, "{app}");
        }
    }

    #[test]
    fn names_stay_in_the_folder() {
        assert!(clean("wordcraft", "wordcraft_bg.wasm").is_some());
        assert!(clean("wordcraft", "snippets/eframe-1a/inline0.js").is_some());
        for bad in ["", "../x", "a/../b", "/etc", "a//b", ".x", "a b"] {
            assert!(clean("wordcraft", bad).is_none(), "{bad}");
        }
        assert!(clean("etc", "passwd").is_none());
    }
}
