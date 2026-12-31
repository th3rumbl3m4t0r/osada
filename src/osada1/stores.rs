//! Where each home and group folder is kept (Round 26, D-R4): this node's disk (as always), or a
//! storage group (vfs::group). `file_stores` in the database names the group of those kept in one;
//! a location not there is on this node's disk.
//!
//! Moving one (admin → files → where each home is kept): everything is copied to the new place
//! while it stays in use, then what changed meanwhile, then for a last pass the location is read
//! only (a minute at most), then the new place is the one used, then the old copy is removed. The
//! move is a transfer (crate::transfers): admin → nodes shows how far it is.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::{
    App,
    auth::Admin,
    error::{AppError, Res},
    vfs::{
        Backend, ByteStream, RelPath,
        group::{Catalog, Group, ReadOnly, Unavailable},
        local::Local,
    },
};

/// Locations in their last pass (read only), and what each move is doing.
static FINAL: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static MOVES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn ensure(app: &App) -> Res<()> {
    ensure_tables(&app.db)
}

pub fn ensure_tables(db: &super::db::Db) -> Res<()> {
    db.with(|c| c.execute_batch("CREATE TABLE IF NOT EXISTS file_stores (owner TEXT PRIMARY KEY, store TEXT NOT NULL, since INTEGER NOT NULL)"))
}

/// The storage group `owner` (`u:<user>`, `g:<group folder>`) is kept in; none: this node's disk.
pub fn store_of(app: &App, owner: &str) -> Option<String> {
    ensure(app).ok()?;
    app.db.opt(|c| c.query_row("SELECT store FROM file_stores WHERE owner = ?1", [owner], |r| r.get::<_, String>(0)).optional()).ok().flatten().flatten()
}

/// A storage group as this node reaches it, with the group's key (pieces sealed at rest, D7).
pub fn ctx_of(app: &App, group: &str) -> Option<crate::groups::Ctx> {
    let mut c = app.bridge.as_ref().and_then(|b| b.group_ctx(group))?;
    c.key = Some(app.key.derive(&super::crypto::pieces_key_name(group)));
    Some(c)
}

fn group_backend(app: &App, group: &str, owner: &str) -> Arc<dyn Backend> {
    let Some(ctx) = ctx_of(app, group) else {
        return Arc::new(Unavailable(format!("these files are in storage group {group}, which this node cannot reach now")));
    };
    match Catalog::open(&app.cfg.data, group) {
        Ok(cat) => Arc::new(Group::new(cat, owner, Arc::new(ctx))),
        Err(e) => Arc::new(Unavailable(format!("storage group {group}'s catalog: {e}"))),
    }
}

/// The backend of `owner`, whose folder on this node's disk is `local`.
pub fn backend(app: &App, owner: &str, local: PathBuf) -> Arc<dyn Backend> {
    let b: Arc<dyn Backend> = match store_of(app, owner) {
        Some(g) => group_backend(app, &g, owner),
        // the files service on several nodes: the disk with the homes may be another node's (D-R5)
        None => match app.spread.as_ref().and_then(|s| s.remote_disk(app, owner)) {
            Some(b) => b,
            None => Arc::new(Local::new(local, app.tmp_dir())),
        },
    };
    if FINAL.lock().unwrap_or_else(|e| e.into_inner()).contains(owner) { Arc::new(ReadOnly(b)) } else { b }
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/files/stores", get(list))
        .route("/api/files/stores/move", post(start_move))
        .route("/api/files/stores/check", post(check_now))
        .route("/api/files/stores/copy-catalog", post(copy_now))
        .route("/api/files/service", get(service))
        .route("/api/files/service/handover", post(handover))
}

/// The files service on several nodes (crate::spread, D-R5): where it runs, how each node is doing.
async fn service(State(app): State<Arc<App>>, _a: Admin) -> Res<Json<Value>> {
    Ok(Json(match &app.spread {
        Some(s) => s.status(),
        None => json!({ "spread": false, "role": "single", "nodes": [] }),
    }))
}

/// "make leader": the files service's leader moves to another of its nodes.
async fn handover(State(app): State<Arc<App>>, _a: Admin, Json(b): Json<Value>) -> Res<Json<Value>> {
    let s = app.spread.clone().ok_or_else(|| AppError::bad("the files service runs on this node alone"))?;
    let to = crate::placement::NodeId(b["to"].as_str().unwrap_or_default().to_string());
    s.handover(&to).await.map_err(AppError::bad)?;
    Ok(Json(json!({ "ok": true })))
}

/// An owner's folder on this node's disk, for another files node (crate::spread's `vfs` stream).
pub fn local_backend(app: &App, owner: &str) -> Res<Arc<dyn Backend>> {
    if store_of(app, owner).is_some() {
        return Err(AppError::bad("it is kept in a storage group, not on this node's disk"));
    }
    let b: Arc<dyn Backend> = Arc::new(Local::new(local_dir(app, owner)?, app.tmp_dir()));
    Ok(if FINAL.lock().unwrap_or_else(|e| e.into_inner()).contains(owner) { Arc::new(ReadOnly(b)) } else { b })
}

/// The local folder of an owner.
fn local_dir(app: &App, owner: &str) -> Res<PathBuf> {
    if let Some(u) = owner.strip_prefix("u:").filter(|u| super::vfs::valid_name(u)) {
        return Ok(app.user_root(u));
    }
    if let Some(g) = owner.strip_prefix("g:").filter(|g| g.len() == 32 && g.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Ok(app.cfg.data.join("groups").join(g));
    }
    Err(AppError::bad("no such home or group folder"))
}

/// Every home and group folder: where it is kept, how much, and a move going on.
async fn list(State(app): State<Arc<App>>, _a: Admin) -> Res<Json<Value>> {
    ensure(&app)?;
    let users: Vec<String> = app.db.with(|c| {
        let mut s = c.prepare("SELECT username FROM users ORDER BY username")?;
        let rows = s.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    })?;
    // group folders: their names, from the people in them
    let mut names: HashMap<String, String> = HashMap::new();
    if let Some(b) = &app.bridge {
        for p in b.people() {
            for (id, name) in b.groups_of(&p.sub) {
                names.insert(id, name);
            }
        }
    }
    let mut owners: Vec<(String, String, &str)> = users.into_iter().map(|u| (format!("u:{u}"), u, "home")).collect();
    for e in std::fs::read_dir(app.cfg.data.join("groups")).into_iter().flatten().flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            let label = names.get(&id).cloned().unwrap_or_else(|| id[..8].to_string());
            owners.push((format!("g:{id}"), label, "group folder"));
        }
    }
    // group folders kept in a group have no folder here any more
    let stores: Vec<(String, String)> = app.db.with(|c| {
        let mut s = c.prepare("SELECT owner, store FROM file_stores")?;
        let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })?;
    let moves = MOVES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // those kept in a group or being moved, also when no account has the folder's name any more
    for o in stores.iter().map(|x| &x.0).chain(moves.keys()) {
        if owners.iter().any(|x| x.0 == *o) {
            continue;
        }
        if let Some(id) = o.strip_prefix("g:") {
            owners.push((o.clone(), names.get(id).cloned().unwrap_or_else(|| id[..8.min(id.len())].to_string()), "group folder"));
        } else if let Some(u) = o.strip_prefix("u:") {
            owners.push((o.clone(), u.to_string(), "home"));
        }
    }
    let mut out = Vec::new();
    for (owner, label, kind) in owners {
        let store = stores.iter().find(|x| x.0 == owner).map(|x| x.1.clone());
        let b = backend(&app, &owner, local_dir(&app, &owner)?);
        let bytes = b.du(&RelPath::root()).await.ok();
        out.push(json!({ "owner": owner, "label": label, "kind": kind, "store": store, "bytes": bytes, "moving": moves.get(&owner) }));
    }
    // the groups: what their catalogs keep on which node
    let mut groups = serde_json::Map::new();
    for g in app.bridge.as_ref().map(|b| b.storage_group_names()).unwrap_or_default() {
        let by = Catalog::open(&app.cfg.data, &g).ok().and_then(|c| c.by_node().ok()).unwrap_or_default();
        groups.insert(g, json!({ "by_node": by }));
    }
    Ok(Json(json!({ "owners": out, "groups": groups, "node": app.bridge.as_ref().and_then(|b| b.node_id()) })))
}

async fn start_move(State(app): State<Arc<App>>, _a: Admin, Json(b): Json<Value>) -> Res<Json<Value>> {
    ensure(&app)?;
    let owner = b["owner"].as_str().unwrap_or_default().to_string();
    let to = b["to"].as_str().unwrap_or_default().to_string();
    let dir = local_dir(&app, &owner)?;
    let to = if to == "local" || to.is_empty() { None } else { Some(to) };
    if let Some(g) = &to {
        if !app.bridge.as_ref().is_some_and(|b| b.storage_group_names().contains(g)) {
            return Err(AppError::bad(format!("no storage group {g} (save node control first)")));
        }
    }
    if store_of(&app, &owner) == to {
        return Err(AppError::bad("it is kept there already"));
    }
    {
        let mut m = MOVES.lock().unwrap_or_else(|e| e.into_inner());
        if m.get(&owner).is_some_and(|s| !s.starts_with("done") && !s.starts_with("failed")) {
            return Err(AppError::bad("it is being moved already"));
        }
        m.insert(owner.clone(), "starting".into());
    }
    let (a2, o2) = (app.clone(), owner.clone());
    tokio::spawn(async move {
        let r = run_move(&a2, &o2, dir, to).await;
        let s = match r {
            Ok(s) => format!("done: {s}"),
            Err(e) => {
                tracing::warn!("files: moving {o2}: {e}");
                format!("failed: {e}")
            }
        };
        FINAL.lock().unwrap_or_else(|e| e.into_inner()).remove(&o2);
        MOVES.lock().unwrap_or_else(|e| e.into_inner()).insert(o2, s);
    });
    Ok(Json(json!({ "ok": true })))
}

/// A storage group's files checked and repaired now (admin; the same as every 10 minutes).
async fn check_now(State(app): State<Arc<App>>, _a: Admin, Json(b): Json<Value>) -> Res<Json<Value>> {
    let g = b["group"].as_str().unwrap_or_default().to_string();
    if !app.bridge.as_ref().is_some_and(|x| x.storage_group_names().contains(&g)) {
        return Err(AppError::bad(format!("no storage group {g}")));
    }
    let r = scrub_group(&app, &g).await.map_err(AppError::bad)?;
    Ok(Json(json!({ "ok": true, "result": r })))
}

/// A group's catalog copied into the group now (admin; else every minute after a change).
async fn copy_now(State(app): State<Arc<App>>, _a: Admin, Json(b): Json<Value>) -> Res<Json<Value>> {
    let g = b["group"].as_str().unwrap_or_default().to_string();
    let v = copy_catalog(&app, &g, None).await.map_err(AppError::bad)?;
    Ok(Json(json!({ "ok": true, "version": v })))
}

fn say(owner: &str, s: impl Into<String>) {
    MOVES.lock().unwrap_or_else(|e| e.into_inner()).insert(owner.to_string(), s.into());
}

/// Copies what `from` has and `to` has not (or has older) under `d`, down; with `prune`, removes
/// from `to` what `from` no longer has. Files copied.
async fn copy_tree(from: &dyn Backend, to: &dyn Backend, tr: &crate::transfers::Handle, prune: bool, first: bool) -> Result<u64, String> {
    let mut todo = vec![RelPath::root()];
    let mut n = 0;
    while let Some(d) = todo.pop() {
        let mine = from.list(&d).await.map_err(|e| format!("{d}: {e}"))?;
        let theirs: HashMap<String, super::vfs::Entry> = to.list(&d).await.unwrap_or_default().into_iter().map(|e| (e.name.clone(), e)).collect();
        for e in &mine {
            let p = d.child(&e.name).map_err(|x| x.to_string())?;
            let t = theirs.get(&e.name);
            if e.is_dir {
                match t {
                    Some(t) if t.is_dir => {}
                    Some(_) => {
                        to.remove(&p).await.map_err(|x| format!("{p}: {x}"))?;
                        to.mkdir(&p).await.map_err(|x| format!("{p}: {x}"))?;
                    }
                    None => to.mkdir(&p).await.map_err(|x| format!("{p}: {x}"))?,
                }
                todo.push(p);
                continue;
            }
            if t.is_some_and(|t| !t.is_dir && t.size == e.size && t.mtime == e.mtime) {
                if first {
                    tr.skipped(e.size);
                }
                continue;
            }
            if t.is_some_and(|t| t.is_dir) {
                to.remove(&p).await.map_err(|x| format!("{p}: {x}"))?;
            }
            let (_, r) = from.open(&p).await.map_err(|x| format!("{p}: {x}"))?;
            let s: ByteStream = Box::pin(tokio_util::io::ReaderStream::with_capacity(r, 256 * 1024));
            let s = if first { tr.count(s) } else { s };
            to.write(&p, s).await.map_err(|x| format!("{p}: {x}"))?;
            to.set_mtime(&p, e.mtime).await.map_err(|x| format!("{p}: {x}"))?;
            n += 1;
        }
        if prune {
            for (name, _) in theirs.iter().filter(|(name, _)| !mine.iter().any(|m| &m.name == *name)) {
                let p = d.child(name).map_err(|x| x.to_string())?;
                to.remove(&p).await.map_err(|x| format!("{p}: {x}"))?;
            }
        }
    }
    Ok(n)
}

async fn run_move(app: &Arc<App>, owner: &str, dir: PathBuf, to: Option<String>) -> Result<String, String> {
    let from = backend(app, owner, dir.clone());
    let target: Arc<dyn Backend> = match &to {
        Some(g) => group_backend(app, g, owner),
        None => {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            Arc::new(Local::new(dir.clone(), app.tmp_dir()))
        }
    };
    let total = from.du(&RelPath::root()).await.map_err(|e| e.to_string())?;
    let where_to = to.clone().map_or_else(|| "this node's disk".to_string(), |g| format!("storage group {g}"));
    let label = owner.strip_prefix("u:").map_or_else(|| format!("a group folder ({})", &owner[2..10.min(owner.len())]), |u| format!("{u}'s home"));
    let tr = crate::transfers::start("files-move", format!("{label} to {where_to}"), None, None, total);
    say(owner, "copying");
    tr.note("copying");
    let r: Result<u64, String> = async {
        let n1 = copy_tree(&*from, &*target, &tr, true, true).await?;
        say(owner, "copying what changed meanwhile");
        tr.note("copying what changed meanwhile");
        copy_tree(&*from, &*target, &tr, true, false).await?;
        // the last pass: read only, then the switch
        FINAL.lock().unwrap_or_else(|e| e.into_inner()).insert(owner.to_string());
        say(owner, "the last pass (read only)");
        tr.note("the last pass: read only for a moment");
        copy_tree(&*from, &*target, &tr, true, false).await?;
        app.db
            .with(|c| match &to {
                Some(g) => c.execute(
                    "INSERT INTO file_stores (owner, store, since) VALUES (?1, ?2, ?3) ON CONFLICT (owner) DO UPDATE SET store = ?2, since = ?3",
                    params![owner, g, super::db::now()],
                ),
                None => c.execute("DELETE FROM file_stores WHERE owner = ?1", [owner]),
            })
            .map_err(|e| e.msg)?;
        FINAL.lock().unwrap_or_else(|e| e.into_inner()).remove(owner);
        Ok(n1)
    }
    .await;
    let n = match r {
        Ok(n) => n,
        Err(e) => {
            tr.fail(e.clone());
            return Err(e);
        }
    };
    // the old copy goes
    say(owner, "removing the old copy");
    tr.note("removing the old copy");
    tr.set_done(total);
    match &to {
        // to a group: the folder on this disk emptied (the folder itself stays, empty)
        Some(_) => {
            let _ = tokio::task::spawn_blocking(move || {
                for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                    let p = e.path();
                    let _ = if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                }
            })
            .await;
        }
        None => {
            let _ = from.remove(&RelPath::root()).await;
        }
    }
    tr.finish();
    Ok(format!("{n} files to {where_to}"))
}

/// Every 10 minutes (the first a minute after the start): each storage group's files checked, and
/// what lost pieces rebuilt (a node that was down, a disk replaced, a node taken out of the group);
/// a transfer while there is something to rebuild.
pub async fn scrub(app: Arc<App>) {
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    loop {
        let groups = app.bridge.as_ref().map(|b| b.storage_group_names()).unwrap_or_default();
        for g in groups {
            if let Err(e) = scrub_group(&app, &g).await {
                tracing::warn!("storage group {g}: {e}");
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(600)).await;
    }
}

/// Checks one group's files; repairs the degraded ones. What it found, for the log.
pub async fn scrub_group(app: &Arc<App>, g: &str) -> Result<String, String> {
    let Some(ctx) = ctx_of(app, g) else { return Ok("not reachable".into()) };
    let cat = Catalog::open(&app.cfg.data, g).map_err(|e| e.to_string())?;
    let all = cat.manifests().map_err(|e| e.to_string())?;
    let mut tr: Option<crate::transfers::Handle> = None;
    let (mut fixed, mut lost) = (0, 0);
    for (root, path, m) in all {
        // a manifest of a group whose shape changed is left as it is (its pieces still read)
        if m.data != ctx.group.data || m.parity != ctx.group.parity {
            continue;
        }
        let h = ctx.check(&m).await;
        if h.lost > 0 {
            lost += 1;
            tracing::warn!("storage group {g}: {root}{path}: {} of {} stripes lost", h.lost, h.stripes);
            continue;
        }
        // pieces on a node that left the group count as missing too
        let outside = m.stripes.iter().flat_map(|s| &s.pieces).any(|p| p.node.as_ref().is_none_or(|n| !ctx.group.nodes.contains(n)));
        if h.degraded == 0 && !outside {
            continue;
        }
        let t = tr.get_or_insert_with(|| crate::transfers::start("group-repair", format!("storage group {g}: pieces rebuilt"), None, None, 0));
        t.add_total(m.size);
        t.note(format!("{root}{path}"));
        match ctx.repair(&m, Some(t)).await {
            Ok((m2, n)) => {
                if n > 0 && m2 != m {
                    cat.replace_manifest(&root, &path, &m, &m2).map_err(|e| e.to_string())?;
                    fixed += 1;
                }
            }
            Err(e) => tracing::warn!("storage group {g}: repairing {root}{path}: {e}"),
        }
    }
    if let Some(t) = tr {
        t.finish();
    }
    Ok(format!("{fixed} files repaired, {lost} lost"))
}

/// The files kept in storage groups, for the nightly backup: the path in the snapshot
/// (users/<user>/…, groups/<id>/…), a key to open it with ([`backup_open`]), and its record (size,
/// mtime, nanos, SHA-256: what the backup compares and links by).
pub fn backup_items(app: &App) -> Vec<(String, String, (u64, i64, u32, String))> {
    let Ok(rows) = app.db.with(|c| {
        let mut s = c.prepare("SELECT owner, store FROM file_stores")?;
        let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<(String, String)>>>()
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (owner, g) in rows {
        let Ok(cat) = Catalog::open(&app.cfg.data, &g) else { continue };
        let top = if let Some(u) = owner.strip_prefix("u:") { format!("users/{u}") } else if let Some(id) = owner.strip_prefix("g:") { format!("groups/{id}") } else { continue };
        for (path, size, mtime, nanos, sha) in cat.files_of(&owner).unwrap_or_default() {
            out.push((format!("{top}{path}"), format!("{g}\n{owner}\n{path}"), (size, mtime, nanos, sha)));
        }
    }
    out
}

/// A file of [`backup_items`], as a stream.
pub async fn backup_open(app: &App, key: &str) -> Result<ByteStream, String> {
    let mut it = key.splitn(3, '\n');
    let (Some(g), Some(owner), Some(path)) = (it.next(), it.next(), it.next()) else { return Err("not a key".into()) };
    let b = group_backend(app, g, owner);
    let (_, r) = b.open(&RelPath::parse(path).map_err(|e| e.to_string())?).await.map_err(|e| e.to_string())?;
    Ok(Box::pin(tokio_util::io::ReaderStream::with_capacity(r, 256 * 1024)))
}

/// Every minute: each storage group's catalog, when it changed, copied into the group itself, and
/// the copy's manifest kept on every node of the group (a note `catalog-<group>`): the names of
/// the files outlive this node's disk. The copy before is removed once the new one is everywhere.
pub async fn copy_catalogs(app: Arc<App>) {
    let mut last: HashMap<String, String> = HashMap::new();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        for g in app.bridge.as_ref().map(|b| b.storage_group_names()).unwrap_or_default() {
            match copy_catalog(&app, &g, last.get(&g)).await {
                Ok(Some(v)) => {
                    last.insert(g, v);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!("storage group {g}: copying its catalog: {e}"),
            }
        }
    }
}

/// Copies one group's catalog if it changed since `seen`; the version copied.
pub async fn copy_catalog(app: &Arc<App>, g: &str, seen: Option<&String>) -> Result<Option<String>, String> {
    let Some(ctx) = ctx_of(app, g) else { return Ok(None) };
    let cat = Catalog::open(&app.cfg.data, g).map_err(|e| e.to_string())?;
    let v = cat.version().map_err(|e| e.to_string())?;
    if seen == Some(&v) {
        return Ok(None);
    }
    let dir = app.cfg.data.join("catalog");
    let tmp = dir.join(format!(".{g}.copy.db"));
    {
        let (cat, tmp) = (cat.clone(), tmp.clone());
        tokio::task::spawn_blocking(move || cat.copy_to(&tmp)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    }
    let f = tokio::fs::File::open(&tmp).await.map_err(|e| e.to_string())?;
    let m = ctx.put(f, 0, None).await;
    let _ = tokio::fs::remove_file(&tmp).await;
    let m = m?;
    let note = json!({ "group": g, "at": super::db::now(), "by": ctx.me.0, "version": v, "manifest": m });
    let name = format!("catalog-{g}");
    let mut kept = 0;
    for n in &ctx.group.nodes {
        let r = if *n == ctx.me { ctx.local.meta_put_local(&name, &note) } else { crate::pieces::meta_put(&ctx.link, n, &name, &note).await };
        if r.is_ok() {
            kept += 1;
        }
    }
    // the copy before goes once the new one's note is on every node
    let mine = dir.join(format!("{g}.copy.json"));
    let before: Option<crate::groups::Manifest> = std::fs::read(&mine).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| serde_json::from_value(v["manifest"].clone()).ok());
    let _ = std::fs::write(&mine, serde_json::to_vec(&note).unwrap_or_default());
    if kept == ctx.group.nodes.len() {
        if let Some(old) = before.filter(|o| *o != m) {
            ctx.delete(&old).await;
        }
    }
    Ok(Some(v))
}
