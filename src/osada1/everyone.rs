//! Shared with everyone (Round 47): a file or folder for every account of this instance, to read or
//! to change. Reached as location `e<id>`; listed on the search page (search.rs) and among what
//! is shared (shares.rs). Never with other instances: those are always named people
//! (federation.rs). Not for restricted or confidential items (classes.rs): refused when made, and
//! a share made before the item was classified no longer reaches it.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    routing::{delete, get},
    Json, Router,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::osada1::{
    auth::User,
    classes,
    db::now,
    error::{AppError, Res},
    files::{self, Target},
    vfs::RelPath,
    App,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/everyone", get(list).post(create)).route("/api/everyone/{id}", delete(remove))
}

/// One share with everyone, as a row says it.
pub struct Row {
    pub id: i64,
    pub owner_id: i64,
    pub owner: String,
    pub mount: Option<i64>,
    pub group: Option<String>,
    pub path: String,
    pub is_dir: bool,
    pub write: bool,
    pub created: i64,
}

impl Row {
    pub fn store(&self) -> String {
        match &self.group {
            Some(g) => format!("g{g}"),
            None => files::store_id(self.owner_id, self.mount),
        }
    }
}

const COLS: &str = "e.id, e.owner_id, u.username, e.mount_id, e.group_id, e.path, e.is_dir, e.can_write, e.created";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        owner_id: r.get(1)?,
        owner: r.get(2)?,
        mount: r.get(3)?,
        group: r.get(4)?,
        path: r.get(5)?,
        is_dir: r.get(6)?,
        write: r.get(7)?,
        created: r.get(8)?,
    })
}

/// Every share with everyone whose owner is still here.
pub fn all(app: &App) -> Res<Vec<Row>> {
    app.db.with(|c| {
        let mut st = c.prepare(&format!("SELECT {COLS} FROM everyone_shares e JOIN users u ON u.id = e.owner_id WHERE u.disabled = 0 ORDER BY e.created DESC"))?;
        let v = st.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>();
        v
    })
}

pub fn one(app: &App, id: i64) -> Res<Option<Row>> {
    app.db.opt(|c| c.query_row(&format!("SELECT {COLS} FROM everyone_shares e JOIN users u ON u.id = e.owner_id WHERE e.id = ?1 AND u.disabled = 0"), [id], row))
}

/// Location `e<id>` for anyone signed in here.
pub async fn resolve(app: &App, user: &User, id: i64, sub: RelPath) -> Res<Target> {
    let _ = user;
    let r = one(app, id)?.ok_or_else(AppError::not_found)?;
    let root = RelPath::parse(&r.path)?;
    if !r.is_dir && !sub.is_root() {
        return Err(AppError::not_found());
    }
    let backend = match &r.group {
        Some(g) => {
            if g.len() != 32 || !g.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(AppError::not_found());
            }
            let dir = app.cfg.data.join("groups").join(g);
            crate::osada1::stores::backend(app, &format!("g:{g}"), dir)
        }
        None => files::owner_backend(app, &r.owner, r.mount).await?,
    };
    let t = Target {
        backend,
        path: root.join(&sub),
        root_name: root.name().unwrap_or("shared").to_string(),
        root,
        write: r.write,
        owner: r.owner_id,
        mount: r.mount,
        group: r.group.clone(),
    };
    classes::check(&t, classes::BY_EVERYONE)?;
    Ok(t)
}

fn json_of(app: &App, r: &Row, people: &[crate::osada1::users::Local]) -> Value {
    let name = r.path.rsplit('/').next().unwrap_or(&r.path).to_string();
    let p = people.iter().find(|p| p.username == r.owner);
    let l = classes::level(&r.store(), &r.path);
    let _ = app;
    json!({
        "id": r.id, "loc": format!("e{}", r.id), "name": name, "dir": r.is_dir, "write": r.write, "created": r.created,
        "user": r.owner, "display": p.map(|p| p.display.clone()), "upn": p.map(|p| p.upn.clone()),
        "group": r.group, "class": classes::name(l), "blocked": l > classes::BY_EVERYONE,
    })
}

/// Everything shared with everyone (what classification now keeps from everyone left out, except
/// for whoever shared it).
async fn list(State(app): State<Arc<App>>, user: User) -> Res<Json<Value>> {
    let people = crate::osada1::users::people_index(&app);
    let rows = all(&app)?;
    let out: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut v = json_of(&app, r, &people);
            v["mine"] = json!(r.owner_id == user.id);
            if r.owner_id == user.id {
                v["path"] = json!(r.path);
                v["in"] = json!(match (&r.group, r.mount) {
                    (Some(g), _) => format!("g{g}"),
                    (None, Some(m)) => format!("m{m}"),
                    _ => "home".to_string(),
                });
            }
            v
        })
        .filter(|v| v["mine"].as_bool().unwrap_or(false) || !v["blocked"].as_bool().unwrap_or(false))
        .collect();
    Ok(Json(json!(out)))
}

/// The share with everyone of an item (share window), if there is one.
pub fn of_item(app: &App, t: &Target) -> Res<Option<Value>> {
    let path = t.path.to_string();
    let r = match &t.group {
        Some(g) => app.db.opt(|c| c.query_row(&format!("SELECT {COLS} FROM everyone_shares e JOIN users u ON u.id = e.owner_id WHERE e.group_id = ?1 AND e.path = ?2"), params![g, path], row))?,
        None => app.db.opt(|c| {
            c.query_row(
                &format!("SELECT {COLS} FROM everyone_shares e JOIN users u ON u.id = e.owner_id WHERE e.group_id IS NULL AND e.owner_id = ?1 AND IFNULL(e.mount_id, 0) = ?2 AND e.path = ?3"),
                params![t.owner, t.mount.unwrap_or(0), path],
                row,
            )
        })?,
    };
    Ok(r.map(|r| json!({ "id": r.id, "write": r.write, "created": r.created, "loc": format!("e{}", r.id) })))
}

#[derive(Deserialize)]
struct Req {
    loc: String,
    path: String,
    #[serde(default)]
    write: bool,
}

async fn create(State(app): State<Arc<App>>, user: User, Json(req): Json<Req>) -> Res<Json<Value>> {
    if req.loc.starts_with('s') || req.loc.starts_with('e') {
        return Err(AppError::bad("things shared with you cannot be shared on"));
    }
    let t = files::resolve(&app, &user, &req.loc, &req.path).await?;
    if t.path.is_root() {
        return Err(AppError::bad("share a folder or file, not the whole location"));
    }
    let e = t.backend.stat(&t.path).await?;
    let l = classes::level(&files::store_of(&t), &t.path.to_string());
    if l > classes::BY_EVERYONE {
        return Err(AppError::bad(format!("a {} item is shared with named people only, not with everyone", classes::name(l))));
    }
    let path = t.path.to_string();
    let id = app.db.with(|c| {
        let have: Option<i64> = match &t.group {
            Some(g) => c.query_row("SELECT id FROM everyone_shares WHERE group_id = ?1 AND path = ?2", params![g, path], |r| r.get(0)).ok(),
            None => c
                .query_row(
                    "SELECT id FROM everyone_shares WHERE group_id IS NULL AND owner_id = ?1 AND IFNULL(mount_id, 0) = ?2 AND path = ?3",
                    params![t.owner, t.mount.unwrap_or(0), path],
                    |r| r.get(0),
                )
                .ok(),
        };
        match have {
            Some(id) => {
                c.execute("UPDATE everyone_shares SET can_write = ?2, is_dir = ?3 WHERE id = ?1", params![id, req.write, e.is_dir])?;
                Ok(id)
            }
            None => {
                c.execute(
                    "INSERT INTO everyone_shares (owner_id, mount_id, group_id, path, is_dir, can_write, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![t.owner, t.mount, t.group, path, e.is_dir, req.write, now()],
                )?;
                Ok(c.last_insert_rowid())
            }
        }
    })?;
    crate::activity::record(1, "files", "share_made", &user.username, &path, json!(format!("with everyone{}", if req.write { ", may change it" } else { "" })), Some(&req.loc));
    Ok(Json(json!({ "id": id, "loc": format!("e{id}") })))
}

/// Who shared it, or for a group's folder any member, or an admin, stops it.
async fn remove(State(app): State<Arc<App>>, user: User, Path(id): Path<i64>) -> Res<Json<Value>> {
    let r = one(&app, id)?.ok_or_else(AppError::not_found)?;
    let member = r.group.as_deref().is_some_and(|g| crate::osada1::shares::is_member(&app, &user, g));
    if r.owner_id != user.id && !member && !user.admin {
        return Err(AppError::not_found());
    }
    app.db.with(|c| c.execute("DELETE FROM everyone_shares WHERE id = ?1", [id]))?;
    crate::activity::record(1, "files", "share_removed", &user.username, &r.path, json!("with everyone"), None);
    Ok(Json(json!({ "ok": true })))
}

/// An item moved or deleted (files.rs): its share with everyone follows, or goes.
pub fn moved(app: &App, t: &Target, from: &str, to: Option<&str>) {
    let cond = "(path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/')";
    let _ = app.db.with(|c| match (&t.group, to) {
        (Some(g), Some(to)) => c.execute(&format!("UPDATE everyone_shares SET path = ?3 || substr(path, length(?1) + 1) WHERE group_id = ?2 AND {cond}"), params![from, g, to]),
        (Some(g), None) => c.execute(&format!("DELETE FROM everyone_shares WHERE group_id = ?2 AND {cond}"), params![from, g]),
        (None, Some(to)) => c.execute(
            &format!("UPDATE everyone_shares SET path = ?4 || substr(path, length(?1) + 1) WHERE group_id IS NULL AND owner_id = ?2 AND IFNULL(mount_id, 0) = ?3 AND {cond}"),
            params![from, t.owner, t.mount.unwrap_or(0), to],
        ),
        (None, None) => c.execute(
            &format!("DELETE FROM everyone_shares WHERE group_id IS NULL AND owner_id = ?2 AND IFNULL(mount_id, 0) = ?3 AND {cond}"),
            params![from, t.owner, t.mount.unwrap_or(0)],
        ),
    });
}
