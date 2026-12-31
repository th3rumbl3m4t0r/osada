//! Themes (Round 49): how the pages look is each person's to say. The look itself is a setting of
//! the account (`skin` in user_prefs, users.rs): `x11` (the default), `modern` (the left menu of
//! icons, static1/skin.js and skin.css) or `t<id>`, a theme of this table. A theme is a style sheet
//! of its own laid over one of the two built-in looks (its `base`); its author keeps it to
//! themselves or shares it with everyone of this instance, who may then pick it or take a copy.
//! The pages load it as `/api/themes/<id>.css?v=<updated>` (style-src 'self'), so a theme cannot
//! bring scripts; it may not reach anything outside it either: no `@import`, and `url()` only for
//! `data:` (images and fonts written into the sheet). See the wiki's "Themes" page.
//!
//! `GET /api/themes`: mine and the shared ones; `POST /api/themes {name, base, css, shared}`;
//! `GET|PUT|DELETE /api/themes/<id>` (changed by its author; removed by its author or an admin;
//! the people who used it go back to its base).

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::osada1::{
    auth::User,
    db::now,
    error::{AppError, Res},
    App,
};

pub const BASES: &[&str] = &["x11", "modern"];
const CSS_MAX: usize = 256 << 10;
const NAME_MAX: usize = 60;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/themes", get(list).post(create))
        .route("/api/themes/{id}", get(one).put(change).delete(remove))
}

pub fn migrate(c: &rusqlite::Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS themes (
           id INTEGER PRIMARY KEY, owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
           name TEXT NOT NULL, base TEXT NOT NULL, css TEXT NOT NULL, shared INTEGER NOT NULL DEFAULT 0,
           created INTEGER NOT NULL, updated INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS themes_owner ON themes(owner_id);",
    )
}

struct Theme {
    id: i64,
    owner_id: i64,
    owner: String,
    name: String,
    base: String,
    css: String,
    shared: bool,
    updated: i64,
    owner_disabled: bool,
}

const COLS: &str = "t.id, t.owner_id, u.username, t.name, t.base, t.css, t.shared, t.updated, u.disabled";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Theme> {
    Ok(Theme { id: r.get(0)?, owner_id: r.get(1)?, owner: r.get(2)?, name: r.get(3)?, base: r.get(4)?, css: r.get(5)?, shared: r.get(6)?, updated: r.get(7)?, owner_disabled: r.get(8)? })
}

impl Theme {
    fn brief(&self, me: &User) -> Value {
        json!({ "id": self.id, "skin": format!("t{}", self.id), "name": self.name, "base": self.base, "shared": self.shared,
                "owner": self.owner, "mine": self.owner_id == me.id, "updated": self.updated, "size": self.css.len() })
    }
}

fn get_theme(app: &App, id: i64) -> Res<Option<Theme>> {
    Ok(app.db.with(|c| c.query_row(&format!("SELECT {COLS} FROM themes t JOIN users u ON u.id = t.owner_id WHERE t.id = ?1"), [id], row).optional())?)
}

/// A theme this person may use: their own, or one shared by someone not disabled.
fn usable(app: &App, me: &User, id: i64) -> Res<Theme> {
    let t = get_theme(app, id)?.ok_or_else(AppError::not_found)?;
    if t.owner_id == me.id || (t.shared && !t.owner_disabled) {
        Ok(t)
    } else {
        Err(AppError::not_found())
    }
}

/// What a skin setting may say: x11, modern, or a theme this person may use.
pub fn skin_ok(app: &App, me: &User, v: &str) -> bool {
    if BASES.contains(&v) {
        return true;
    }
    v.strip_prefix('t').and_then(|n| n.parse::<i64>().ok()).is_some_and(|id| usable(app, me, id).is_ok())
}

/// The account's look for /api/me: the skin, its base, and the sheet to load (a theme's).
pub fn skin_of(app: &App, me: &User, pref: Option<&str>) -> Value {
    let pref = pref.unwrap_or("x11");
    if BASES.contains(&pref) {
        return json!({ "skin": pref, "base": pref, "css": null });
    }
    match pref.strip_prefix('t').and_then(|n| n.parse::<i64>().ok()).and_then(|id| usable(app, me, id).ok()) {
        Some(t) => json!({ "skin": pref, "base": t.base, "css": format!("/api/themes/{}.css?v={}", t.id, t.updated), "name": t.name }),
        // gone or no longer shared: the plain x11 look
        None => json!({ "skin": "x11", "base": "x11", "css": null }),
    }
}

/// A sheet that stays inside the page: no @import, no url() but data:, no escapes that would
/// hide either, not too big (it is served as a file of its own, text/css, never inside a page). Returns why not.
pub fn check_css(css: &str) -> Result<(), String> {
    if css.len() > CSS_MAX {
        return Err(format!("a theme is at most {} KiB", CSS_MAX >> 10));
    }
    let low = css.to_ascii_lowercase();
    // CSS escapes (\75 rl, \40 import, u\rl) would hide what is said below: not in a theme
    if low.split('\\').skip(1).any(|s| s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())) {
        return Err("no escapes of letters and digits (\\xx) in a theme; write the characters themselves".into());
    }
    if low.contains("@import") {
        return Err("no @import: a theme is one sheet".into());
    }
    if low.contains("expression(") || low.contains("javascript:") || low.contains("-moz-binding") || low.contains("behavior:") {
        return Err("no scripts in a theme".into());
    }
    let mut rest = low.as_str();
    while let Some(i) = rest.find("url(") {
        let arg = rest[i + 4..].trim_start().trim_start_matches(['"', '\'']).trim_start();
        if !arg.starts_with("data:") {
            return Err("url() only with data: (pictures and fonts written into the sheet); nothing from elsewhere".into());
        }
        rest = &rest[i + 4..];
    }
    // so would image-set("x.png"), its second picture too
    if low.contains("image-set(") || low.contains("image(") {
        return Err("no image-set() or image() in a theme: url(data:…)".into());
    }
    // and src: "x" in @font-face
    for f in ["src:"] {
        let mut rest = low.as_str();
        while let Some(i) = rest.find(f) {
            let after = rest[i + f.len()..].trim_start();
            if after.starts_with('"') || after.starts_with('\'') {
                return Err(format!("{f} only with url(data:…)"));
            }
            rest = &rest[i + f.len()..];
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct ThemeReq {
    name: Option<String>,
    base: Option<String>,
    css: Option<String>,
    shared: Option<bool>,
}

fn clean_name(n: &str) -> Res<String> {
    let n = n.trim();
    if n.is_empty() || n.chars().count() > NAME_MAX || n.chars().any(char::is_control) {
        return Err(AppError::bad(format!("a theme's name: 1 to {NAME_MAX} characters")));
    }
    Ok(n.to_string())
}

async fn list(State(app): State<Arc<App>>, me: User) -> Res<Json<Value>> {
    let all: Vec<Theme> = app.db.with(|c| {
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM themes t JOIN users u ON u.id = t.owner_id WHERE t.owner_id = ?1 OR (t.shared = 1 AND u.disabled = 0) ORDER BY lower(t.name), t.id"
        ))?;
        let v = st.query_map([me.id], row)?.collect::<rusqlite::Result<Vec<_>>>();
        v
    })?;
    let (mine, other): (Vec<_>, Vec<_>) = all.iter().partition(|t| t.owner_id == me.id);
    Ok(Json(json!({
        "bases": BASES,
        "mine": mine.iter().map(|t| t.brief(&me)).collect::<Vec<_>>(),
        "shared": other.iter().map(|t| t.brief(&me)).collect::<Vec<_>>(),
    })))
}

async fn create(State(app): State<Arc<App>>, me: User, Json(r): Json<ThemeReq>) -> Res<Json<Value>> {
    let name = clean_name(r.name.as_deref().unwrap_or(""))?;
    let base = r.base.unwrap_or_else(|| "modern".into());
    if !BASES.contains(&base.as_str()) {
        return Err(AppError::bad("base: x11 or modern"));
    }
    let css = r.css.unwrap_or_default();
    check_css(&css).map_err(AppError::bad)?;
    let n: i64 = app.db.with(|c| c.query_row("SELECT count(*) FROM themes WHERE owner_id = ?1", [me.id], |r| r.get(0)))?;
    if n >= 50 {
        return Err(AppError::bad("at most 50 themes each"));
    }
    let t = now();
    let id = app.db.with(|c| {
        c.execute(
            "INSERT INTO themes (owner_id, name, base, css, shared, created, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![me.id, name, base, css, r.shared.unwrap_or(false), t],
        )?;
        Ok(c.last_insert_rowid())
    })?;
    let th = get_theme(&app, id)?.ok_or_else(AppError::not_found)?;
    Ok(Json(th.brief(&me)))
}

/// `/api/themes/<id>`: the theme with its sheet; `/api/themes/<id>.css`: the sheet, for the page.
async fn one(State(app): State<Arc<App>>, me: User, Path(id): Path<String>, headers: HeaderMap) -> Res<Response> {
    if let Some(n) = id.strip_suffix(".css") {
        let t = usable(&app, &me, n.parse().map_err(|_| AppError::not_found())?)?;
        let etag = format!("\"t{}-{}\"", t.id, t.updated);
        if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
            return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response());
        }
        return Ok((
            [
                (header::CONTENT_TYPE, "text/css; charset=utf-8".to_string()),
                (header::CACHE_CONTROL, "private, max-age=31536000, immutable".to_string()),
                (header::ETAG, etag),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            ],
            t.css,
        )
            .into_response());
    }
    let t = usable(&app, &me, id.parse().map_err(|_| AppError::not_found())?)?;
    let mut v = t.brief(&me);
    v["css"] = json!(t.css);
    Ok(Json(v).into_response())
}

async fn change(State(app): State<Arc<App>>, me: User, Path(id): Path<i64>, Json(r): Json<ThemeReq>) -> Res<Json<Value>> {
    let t = get_theme(&app, id)?.ok_or_else(AppError::not_found)?;
    if t.owner_id != me.id {
        return Err(if t.shared { AppError::forbidden() } else { AppError::not_found() });
    }
    let name = match r.name { Some(n) => clean_name(&n)?, None => t.name };
    let base = r.base.unwrap_or(t.base);
    if !BASES.contains(&base.as_str()) {
        return Err(AppError::bad("base: x11 or modern"));
    }
    let css = match r.css {
        Some(c) => {
            check_css(&c).map_err(AppError::bad)?;
            c
        }
        None => t.css,
    };
    let shared = r.shared.unwrap_or(t.shared);
    // a change is a new version of the sheet: newer than the last, also within the same second
    let up = now().max(t.updated + 1);
    app.db.with(|c| {
        c.execute("UPDATE themes SET name = ?1, base = ?2, css = ?3, shared = ?4, updated = ?5 WHERE id = ?6", params![name, base, css, shared, up, id])
    })?;
    if !shared {
        // no longer shared: the others who used it go back to the default
        app.db.with(|c| c.execute("DELETE FROM user_prefs WHERE name = 'skin' AND value = ?1 AND user_id != ?2", params![json!(format!("t{id}")).to_string(), me.id]))?;
    }
    let th = get_theme(&app, id)?.ok_or_else(AppError::not_found)?;
    Ok(Json(th.brief(&me)))
}

async fn remove(State(app): State<Arc<App>>, me: User, Path(id): Path<i64>) -> Res<Json<Value>> {
    let t = get_theme(&app, id)?.ok_or_else(AppError::not_found)?;
    if t.owner_id != me.id && !(me.admin && t.shared) {
        return Err(if t.shared { AppError::forbidden() } else { AppError::not_found() });
    }
    app.db.with(|c| {
        c.execute("DELETE FROM themes WHERE id = ?1", [id])?;
        c.execute("DELETE FROM user_prefs WHERE name = 'skin' AND value = ?1", [json!(format!("t{id}")).to_string()])
    })?;
    Ok(Json(json!({ "removed": id })))
}

#[cfg(test)]
mod tests {
    use super::check_css;

    #[test]
    fn sheets_stay_inside() {
        assert!(check_css(":root { --accent: #c05; } .sb a { border-radius: 8px }").is_ok());
        assert!(check_css("body { background: url(data:image/png;base64,AAAA) }").is_ok());
        assert!(check_css("body { background: url( 'data:image/svg+xml,<svg><path/></svg>' ) }").is_ok());
        assert!(check_css("@import url(x.css);").is_err());
        assert!(check_css("a { background: url(https://example.com/x?) }").is_err());
        assert!(check_css("a { background: URL(//example.com/x) }").is_err());
        assert!(check_css("a { background: \\75 rl(//example.com/x) }").is_err());
        assert!(check_css("@font-face { src: 'x.woff' }").is_err());
        assert!(check_css("a { background: image-set('x.png' 1x) }").is_err());
        assert!(check_css("a::before { content: '\\2192' }").is_err());
        assert!(check_css("a::before { content: '→' }").is_ok());
        assert!(check_css("a { width: expression(alert(1)) }").is_err());
        assert!(check_css(&"a".repeat(300 << 10)).is_err());
    }
}
