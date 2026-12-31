//! Checking a file out (Round 62): one person takes a file for some days, to work on it offline or
//! undisturbed; the others look at it, with who has it and until when. It is a lock (locks.rs) of
//! the person's own: whatever changes files here asks the locks, so nothing else has to know.
//!
//! `POST /api/checkout {loc, path, days}` takes it (423: somebody has it, or edits it now; with
//! `force` from those who edit it in a Craft room, whose every change is there already),
//! `/api/checkout/end {loc, path}` gives it back; the owner of the storage, a member of the group
//! or an administrator may end somebody else's (`force`), whose work then comes back as a copy or a
//! merge when they are online again (rooms.rs: their editor's next join).

use std::sync::{Arc, LazyLock, Mutex};

use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::osada1::{
    auth::User,
    edits,
    error::{AppError, Res},
    files::{resolve, store_of},
    locks::{self, Lock},
    App,
};

const DAYS: u64 = 14;
const DAYS_MAX: u64 = 90;

/// A checkout as it is kept in data/checkouts.json.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Kept {
    token: String,
    store: String,
    path: String,
    user_id: i64,
    user: String,
    since: i64,
    until: u64,
}

static WRITTEN: LazyLock<Mutex<Vec<Kept>>> = LazyLock::new(Mutex::default);

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/checkout", post(take)).route("/api/checkout/end", post(end)).route("/api/checkouts", get(mine))
}

/// What is checked out, taken over a restart; written again whenever it changed (moved, ended).
pub fn start(app: &Arc<App>) {
    let p = app.cfg.data.join("checkouts.json");
    let list: Vec<Kept> = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    for k in &list {
        locks::check_out(
            Lock {
                token: k.token.clone(), store: k.store.clone(), path: k.path.clone(), user_id: k.user_id, user: k.user.clone(), owner: "osada".into(), owner_href: false,
                exclusive: true, deep: false, secs: 0, since: k.since, until_ms: k.until, checkout: true,
            },
            k.until,
        );
    }
    *WRITTEN.lock().unwrap_or_else(|e| e.into_inner()) = list;
    let app = app.clone();
    tokio::spawn(async move {
        let mut t = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            t.tick().await;
            keep(&app);
        }
    });
}

fn keep(app: &App) {
    let mut now: Vec<Kept> = locks::checked_out()
        .into_iter()
        .map(|l| Kept { token: l.token, store: l.store, path: l.path, user_id: l.user_id, user: l.user, since: l.since, until: l.until_ms })
        .collect();
    now.sort_by(|a, b| a.token.cmp(&b.token));
    let mut was = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    if *was == now {
        return;
    }
    let p = app.cfg.data.join("checkouts.json");
    let t = app.cfg.data.join("checkouts.json.new");
    let done = serde_json::to_vec_pretty(&now).map_err(std::io::Error::other).and_then(|b| std::fs::write(&t, b)).and_then(|()| std::fs::rename(&t, &p));
    match done {
        Ok(()) => *was = now,
        Err(e) => tracing::error!("checkouts.json: {e}"),
    }
}

#[derive(Deserialize)]
struct Req {
    loc: String,
    path: String,
    #[serde(default)]
    days: Option<u64>,
    #[serde(default)]
    force: bool,
}

async fn take(State(app): State<Arc<App>>, user: User, Json(req): Json<Req>) -> Res<Json<Value>> {
    let t = resolve(&app, &user, &req.loc, &req.path).await?;
    if !t.write {
        return Err(AppError::forbidden());
    }
    if t.backend.stat(&t.path).await?.is_dir {
        return Err(AppError::bad("a file is checked out, not a folder"));
    }
    let (store, path) = (store_of(&t), t.path.to_string());
    let until = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) + req.days.unwrap_or(DAYS).clamp(1, DAYS_MAX) * 86_400_000;
    // theirs already: for longer
    let have = locks::blocking(&store, &path, false).into_iter().find(|l| l.checkout && l.user_id == user.id);
    let l = match have {
        Some(l) => locks::check_out(l, until),
        None if locks::many_checked_out(user.id) => return Err(AppError::bad("you have too many files checked out: give some back first")),
        None => {
            let w = locks::Want { store: &store, path: &path, user_id: user.id, user: &user.username, owner: "osada", owner_href: false, exclusive: true, deep: false, secs: 60 };
            let live = if req.force { crate::osada1::rooms::members(&store, &path) } else { Vec::new() };
            let editors: Vec<_> = edits::editors(&store, &path).into_iter().filter(|e| !live.contains(&e.user_id)).collect();
            let l = locks::take(&w, &editors)
                .map_err(|h| AppError::new(StatusCode::LOCKED, format!("locked: {} has it open in {}", h.user, h.app)))?;
            locks::check_out(l, until)
        }
    };
    keep(&app);
    edits::lock_changed(&store, &path, Some(&l));
    crate::osada1::files::note(1, "checkout", &user.username, t.owner, t.mount, t.group.as_deref(), &t.path, None, None, "web");
    Ok(Json(l.json(user.id)))
}

async fn end(State(app): State<Arc<App>>, user: User, Json(req): Json<Req>) -> Res<Json<Value>> {
    let t = resolve(&app, &user, &req.loc, &req.path).await?;
    let (store, path) = (store_of(&t), t.path.to_string());
    let Some(l) = locks::blocking(&store, &path, false).into_iter().find(|l| l.checkout) else { return Ok(Json(json!({ "ended": false }))) };
    if l.user_id != user.id {
        // the storage's owner, a member of the group whose folder it is, or an administrator
        let may = user.admin || (t.write && (t.owner == user.id || t.group.is_some()));
        if !may || !req.force {
            return Err(AppError::forbidden());
        }
    }
    locks::give_back(&l.token);
    keep(&app);
    edits::lock_changed(&store, &path, None);
    crate::osada1::files::note(1, "checkin", &user.username, t.owner, t.mount, t.group.as_deref(), &t.path, None, None, if l.user_id == user.id { "web" } else { "force" });
    Ok(Json(json!({ "ended": true })))
}

/// What this person has checked out.
async fn mine(user: User) -> Json<Value> {
    Json(json!(locks::checked_out().iter().filter(|l| l.user_id == user.id).map(|l| json!({ "store": l.store, "path": l.path, "since": l.since, "until": l.until_ms / 1000 })).collect::<Vec<_>>()))
}
